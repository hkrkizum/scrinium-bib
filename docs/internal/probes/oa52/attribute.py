"""Write per-article attribution and licensing from original JATS metadata."""

import argparse
import json
import re
import sqlite3
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from xml.etree import ElementTree

from corpus import S3, clean, fetch


def permission(xml):
    article = ElementTree.fromstring(xml)
    section = article.find("./front/article-meta/permissions")
    if section is None:
        raise ValueError("missing permissions")
    credit = clean(section.findtext("copyright-statement", ""))
    notice = clean(
        " ".join("".join(p.itertext()) for p in section.findall("./license/license-p"))
    )
    links = set(
        re.findall(
            r"https?://creativecommons\.org/licenses/by/([0-9]+\.[0-9]+)/?",
            ElementTree.tostring(section, encoding="unicode"),
        )
    )
    if len(links) != 1:
        raise ValueError("missing or ambiguous CC BY license")
    return (
        credit,
        "https://creativecommons.org/licenses/by/" + links.pop() + "/",
        notice,
    )


def discover(row):
    pmc = row["pmcid"]
    if not re.fullmatch("PMC[0-9]+", pmc):
        raise ValueError("invalid PMCID")
    link = S3 + pmc + ".1/" + pmc + ".1.xml"
    try:
        credit, license_url, notice = permission(fetch(link))
    except ValueError as exc:
        print(pmc, exc, flush=True)
        return None
    return {
        **dict(row),
        "license_url": license_url,
        "copyright": credit,
        "notice": notice,
        "permissions_source": link,
        "article": "https://doi.org/" + row["doi"],
        "changes": "PDF unmodified. Page text extracted by Poppler. Title and abstract text normalized from Europe PMC.",
    }


def attribute(root):
    db = sqlite3.connect(
        (root / "corpus.sqlite3").resolve().as_uri() + "?mode=ro", uri=True
    )
    db.row_factory = sqlite3.Row
    rows = db.execute("""SELECT id,field,rank,title,authors,journal,published,doi,pmid,pmcid,
              path,source,sha256,bytes,page_count,license FROM papers ORDER BY id""").fetchall()
    db.close()
    with ThreadPoolExecutor(4) as pool:
        credits = list(pool.map(discover, rows))
    if len(credits) != 150 or None in credits:
        raise ValueError("incomplete attribution")
    out = root / "attribution.jsonl"
    out.write_text(
        "".join(json.dumps(row, ensure_ascii=False) + "\n" for row in credits),
        encoding="utf-8",
    )
    print("attributions", len(credits))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    attribute(parser.parse_args().root)
