"""Draw an English CC BY sample from Europe PMC and verify PMC OA PDFs locally."""

import argparse
import csv
import hashlib
import html
import json
import re
import sqlite3
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from datetime import UTC, datetime
from http.client import IncompleteRead
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.parse import urlencode
from urllib.request import Request, urlopen

SEARCH = "https://www.ebi.ac.uk/europepmc/webservices/rest/search?"
S3 = "https://pmc-oa-opendata.s3.amazonaws.com/"
SEED = "scrinium-oa52-v1"
QUERIES = {
    "psychiatry": '(JOURNAL:"Front Psychiatry" OR JOURNAL:"BMC Psychiatry" OR JOURNAL:"Transl Psychiatry" OR JOURNAL:"BJPsych Open" OR JOURNAL:"Psychiatry Res")',
    "machine_learning": '(TITLE:"machine learning" OR TITLE:"deep learning" OR TITLE:"neural network" OR TITLE:"neural networks") AND (JOURNAL:"PeerJ Comput Sci" OR JOURNAL:"Entropy (Basel)" OR JOURNAL:"Sensors (Basel)" OR JOURNAL:"Sci Rep" OR JOURNAL:"PLoS One" OR JOURNAL:"Front Artif Intell")',
    "exercise": '(TITLE:exercise OR TITLE:"resistance training" OR TITLE:"interval training" OR TITLE:"endurance training" OR TITLE:"physical training") AND (ABSTRACT:muscle OR ABSTRACT:glucose OR ABSTRACT:oxygen OR ABSTRACT:metabolism OR ABSTRACT:lactate OR ABSTRACT:endurance OR ABSTRACT:oxidative OR ABSTRACT:mitochondrial OR ABSTRACT:physiological)',
}
FILTER = ' AND FIRST_PDATE:[2024-01-01 TO 2024-12-31] AND OPEN_ACCESS:Y AND HAS_PDF:Y AND HAS_ABSTRACT:Y AND LANG:eng AND LICENSE:"cc by" AND PUB_TYPE:"research-article"'


def fetch(url, limit=12 * 1024 * 1024):
    for attempt in range(3):
        try:
            with urlopen(
                Request(
                    url,
                    headers={
                        "User-Agent": "ScriniumBibOAProbe/1.0 (https://github.com/hkrkizum/scrinium-bib)"
                    },
                ),
                timeout=35,
            ) as response:
                data = response.read(limit + 1)
                if len(data) > limit:
                    raise ValueError("size limit")
                return data
        except (TimeoutError, URLError, IncompleteRead) as exc:
            if attempt == 2 or (
                isinstance(exc, HTTPError) and exc.code in (400, 403, 404)
            ):
                raise
            time.sleep(2**attempt)


def ranking(ids, field):
    return sorted(
        set(ids),
        key=lambda pmc: hashlib.sha256(f"{SEED}/{field}/{pmc}".encode()).digest(),
    )


def frame(field, path):
    if path.exists():
        record = json.loads(path.read_text())
        if record["query"] != QUERIES[field] + FILTER or record["seed"] != SEED:
            raise ValueError("Frame mismatch")
        return record
    query = QUERIES[field] + FILTER
    cursor = "*"
    rows = []
    while True:
        params = {
            "query": query,
            "format": "json",
            "resultType": "lite",
            "pageSize": 1000,
            "cursorMark": cursor,
        }
        response = json.loads(fetch(SEARCH + urlencode(params)))
        found = response["resultList"]["result"]
        rows.extend(found)
        print("frame", field, len(rows), response["hitCount"], flush=True)
        if len(rows) >= response["hitCount"]:
            break
        new = response["nextCursorMark"]
        if not found or new == cursor:
            raise ValueError("Incomplete Europe PMC frame")
        cursor = new
    pmcids = ranking(
        (
            row["pmcid"]
            for row in rows
            if re.fullmatch(r"PMC[0-9]+", row.get("pmcid", ""))
        ),
        field,
    )
    record = {
        "field": field,
        "query": query,
        "seed": SEED,
        "received": len(rows),
        "created": datetime.now(UTC).isoformat(),
        "pmcids": pmcids,
    }
    path.write_text(json.dumps(record, indent=2))
    return record


def metadata(ids):
    if not all(re.fullmatch(r"PMC[0-9]+", pmc) for pmc in ids):
        raise ValueError("Invalid PMCID")
    query = " OR ".join(f"PMCID:{pmc}" for pmc in ids)
    params = {
        "query": query,
        "format": "json",
        "resultType": "core",
        "pageSize": len(ids) * 2,
    }
    data = json.loads(fetch(SEARCH + urlencode(params)))
    return {
        row["pmcid"]: row
        for row in data["resultList"]["result"]
        if row.get("pmcid") in ids
    }


def allowed(row, pmc, doi):
    return (
        row.get("pmcid") == pmc
        and row.get("version") == 1
        and (row.get("doi") or "").lower() == doi.lower()
        and row.get("is_pmc_openaccess") is True
        and row.get("license_code") == "CC BY"
        and row.get("is_retracted") is False
        and re.fullmatch(
            rf"s3://pmc-oa-opendata/{pmc}\.1/{pmc}\.1\.pdf\?md5=[0-9a-f]{{32}}",
            row.get("pdf_url") or "",
        )
        is not None
    )


def page_text(text):
    return [part.strip() for part in text.removesuffix("\f").split("\f")]


def schema(db):
    db.executescript("""
    PRAGMA foreign_keys = ON;
    CREATE TABLE IF NOT EXISTS papers(
        id INTEGER PRIMARY KEY, field TEXT NOT NULL, title TEXT NOT NULL, abstract TEXT NOT NULL,
        path TEXT UNIQUE NOT NULL, doi TEXT UNIQUE NOT NULL COLLATE NOCASE, pmcid TEXT UNIQUE NOT NULL,
        license TEXT NOT NULL CHECK(license='CC BY'), sha256 TEXT UNIQUE NOT NULL,
        source TEXT NOT NULL, keywords TEXT NOT NULL, mesh TEXT NOT NULL, authors TEXT NOT NULL,
        journal TEXT NOT NULL, published TEXT NOT NULL, pmid TEXT NOT NULL, bytes INTEGER NOT NULL,
        page_count INTEGER NOT NULL, rank INTEGER NOT NULL, UNIQUE(field,rank));
    CREATE TABLE IF NOT EXISTS pages(
        paper_id INTEGER NOT NULL REFERENCES papers(id), page INTEGER NOT NULL CHECK(page>=1),
        text TEXT NOT NULL, PRIMARY KEY(paper_id,page)) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS attempts(
        field TEXT, rank INTEGER, pmcid TEXT, status TEXT NOT NULL, PRIMARY KEY(field,rank)) WITHOUT ROWID;
    """)


def save(db, row, pages):
    if len(pages) != row["page_count"]:
        raise ValueError("Page count mismatch")
    with db:
        db.execute(
            """INSERT INTO papers VALUES (:id,:field,:title,:abstract,:path,:doi,:pmcid,
          :license,:sha256,:source,:keywords,:mesh,:authors,:journal,:published,:pmid,:bytes,:page_count,:rank)""",
            row,
        )
        db.execute("INSERT INTO attempts VALUES (:field,:rank,:pmcid,'accepted')", row)
        db.executemany(
            "INSERT INTO pages VALUES (?,?,?)",
            ((row["id"], n, page) for n, page in enumerate(pages, 1)),
        )


def clean(text):
    return " ".join(html.unescape(re.sub("<[^>]+>", " ", text or "")).split())


def inspect_article(row):
    if not row:
        raise ValueError("missing metadata")
    pmc = row["pmcid"]
    doi = (row.get("doi") or "").lower()
    title = clean(row.get("title"))
    abstract = clean(row.get("abstractText"))
    if not (
        doi.startswith("10.")
        and title
        and len(abstract) >= 120
        and row.get("language") == "eng"
        and row.get("license") == "cc by"
        and "research-article" in row.get("pubTypeList", {}).get("pubType", [])
    ):
        raise ValueError("ineligible metadata")
    if re.search(
        r"\b(?:retraction|erratum|correction|corrigendum|retracted|bioweapon|bioterrorism)\b",
        title,
        re.IGNORECASE,
    ):
        raise ValueError("excluded title")
    prefix = S3 + pmc + ".1/" + pmc + ".1"
    entry = json.loads(fetch(prefix + ".json", 2 * 1024 * 1024))
    if not allowed(entry, pmc, doi):
        raise ValueError("archive status")
    data = fetch(prefix + ".pdf", 20 * 1024 * 1024)
    if not data.startswith(b"%PDF-") or b"%%EOF" not in data[-8192:]:
        raise ValueError("invalid PDF")
    if (
        entry["pdf_url"].split("=")[-1]
        != hashlib.md5(data, usedforsecurity=False).hexdigest()
    ):
        raise ValueError("archive digest")
    output = subprocess.run(
        ["pdftotext", "-enc", "UTF-8", "-", "-"],
        input=data,
        capture_output=True,
        timeout=35,
        check=True,
    )
    pages = page_text(output.stdout.decode())
    if sum(map(len, pages)) < 1200:
        raise ValueError("insufficient text")
    if doi not in "".join("".join(pages[:2]).lower().split()):
        raise ValueError("first pages DOI")
    mesh = [
        v.get("descriptorName", "")
        for v in row.get("meshHeadingList", {}).get("meshHeading", [])
    ]
    kw = row.get("keywordList", {}).get("keyword", [])
    record = {
        "title": title,
        "abstract": abstract,
        "pmcid": pmc,
        "doi": doi,
        "path": f"pdf/{pmc}.pdf",
        "license": "CC BY",
        "source": prefix + ".pdf",
        "sha256": hashlib.sha256(data).hexdigest(),
        "bytes": len(data),
        "page_count": len(pages),
        "published": row.get("firstPublicationDate", ""),
        "journal": row["journalInfo"]["journal"]["title"],
        "authors": row.get("authorString", ""),
        "pmid": row.get("pmid", ""),
        "keywords": json.dumps(kw),
        "mesh": json.dumps(mesh),
    }
    return record, pages, data


def candidate(row):
    try:
        return inspect_article(row)
    except HTTPError as exc:
        return f"http {exc.code}"
    except (
        TimeoutError,
        URLError,
        IncompleteRead,
        subprocess.SubprocessError,
        ValueError,
        KeyError,
    ) as exc:
        return str(exc)[:120]


SNAPSHOT = Path(__file__).with_name("sample.csv")


def input_digest(row):
    values = [row[k] for k in ("title", "abstract", "keywords", "mesh")]
    return hashlib.sha256(
        json.dumps(values, separators=(",", ":")).encode()
    ).hexdigest()


def read_sample(rows):
    selected = {field: {} for field in QUERIES}
    seen = set()
    for number, row in enumerate(rows, 1):
        field = row["field"]
        if (
            int(row["id"]) != number
            or number > 150
            or list(QUERIES)[(number - 1) // 50] != field
        ):
            raise ValueError("sample id")
        rank = int(row["rank"])
        if rank <= max(selected[field], default=0):
            raise ValueError("sample rank")
        pmc = row["pmcid"]
        if not re.fullmatch(r"PMC[0-9]+", pmc) or pmc in seen:
            raise ValueError("sample PMCID")
        seen.add(pmc)
        selected[field][rank] = row
    if len(seen) != 150:
        raise ValueError("sample size")
    return selected


def pinned():
    with SNAPSHOT.open(newline="", encoding="ascii") as src:
        return read_sample(csv.DictReader(src))


def match_sample(row, expected):
    if any(
        str(row[key]) != str(expected[key])
        for key in ("id", "field", "rank", "pmcid", "sha256")
    ):
        raise ValueError("snapshot mismatch")
    if "input_sha256" in expected and input_digest(row) != expected["input_sha256"]:
        raise ValueError("snapshot mismatch in title, abstract, keywords or MeSH")


def collect(root, snapshot=False):
    sample = pinned() if snapshot else None
    (root / "pdf").mkdir(parents=True, exist_ok=True)
    db = sqlite3.connect(root / "corpus.sqlite3")
    schema(db)
    taken = {r[0] for r in db.execute("SELECT pmcid FROM papers")}
    with ThreadPoolExecutor(4) as pool:
        for offset, field in enumerate(QUERIES):
            if sample is not None:
                candidates = [
                    (rank, row["pmcid"]) for rank, row in sample[field].items()
                ]
            else:
                record = frame(field, root / (field + ".json"))
                candidates = list(enumerate(record["pmcids"], start=1))
            count = db.execute(
                "SELECT COUNT(*) FROM papers WHERE field=?", (field,)
            ).fetchone()[0]
            start = db.execute(
                "SELECT COALESCE(MAX(rank),0) FROM attempts WHERE field=?", (field,)
            ).fetchone()[0]
            if sample is not None:
                db.row_factory = sqlite3.Row
                for row in db.execute("SELECT * FROM papers WHERE field=?", (field,)):
                    match_sample(row, sample[field][row["rank"]])
            pending = [item for item in candidates if item[0] > start]
            while count < 50 and pending:
                batch = pending[: min(20, 50 - count)]
                pending = pending[len(batch) :]
                meta = metadata([pmc for _, pmc in batch])
                for (start, pmc), result in zip(
                    batch,
                    pool.map(candidate, (meta.get(pmc) for _, pmc in batch)),
                    strict=True,
                ):
                    if pmc in taken:
                        result = "duplicate"
                    if not isinstance(result, str):
                        row, pages, data = result
                        row.update(field=field, id=50 * offset + count + 1, rank=start)
                        if sample is not None:
                            match_sample(row, sample[field][start])
                        size = db.execute(
                            "SELECT COALESCE(SUM(bytes),0) FROM papers"
                        ).fetchone()[0]
                        if size + len(data) > 1_150_000_000:
                            raise ValueError("collection budget")
                        if db.execute(
                            "SELECT 1 FROM papers WHERE doi=? OR sha256=?",
                            (row["doi"], row["sha256"]),
                        ).fetchone():
                            result = "duplicate"
                        else:
                            path = root / row["path"]
                            if path.exists() and path.read_bytes() != data:
                                raise ValueError("unrecognized file")
                            if not path.exists():
                                path.write_bytes(data)
                            save(db, row, pages)
                            taken.add(pmc)
                            count += 1
                            result = "accepted"
                    if result != "accepted":
                        if sample is not None:
                            raise ValueError(f"cannot reproduce {pmc}: {result}")
                        with db:
                            db.execute(
                                "INSERT INTO attempts VALUES(?,?,?,?)",
                                (field, start, pmc, result),
                            )
                    print(field, start, count, pmc, result, flush=True)
            if count != 50:
                raise ValueError("exhausted sampling frame")
    db.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument(
        "--snapshot",
        action="store_true",
        help="Require pinned IDs and content from sample.csv",
    )
    args = parser.parse_args()
    collect(args.output, args.snapshot)
