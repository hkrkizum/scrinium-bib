"""Re-check a complete corpus against the committed study sample without network access."""

import argparse
import hashlib
import json
import os
import re
import sqlite3
import subprocess
from pathlib import Path

from corpus import S3, match_sample, page_text, pinned


def check_pdf(data, row):
    if len(data) != row["bytes"] or hashlib.sha256(data).hexdigest() != row["sha256"]:
        raise ValueError("digest mismatch")
    result = subprocess.run(
        ["pdfinfo", "-"],
        input=data,
        capture_output=True,
        check=True,
        timeout=35,
        env={**os.environ, "LC_ALL": "C"},
    )
    count = re.search(rb"(?m)^Pages:\s+(\d+)", result.stdout)
    if not count or int(count[1]) != row["page_count"]:
        raise ValueError("page count")
    output = subprocess.run(
        ["pdftotext", "-enc", "UTF-8", "-", "-"],
        input=data,
        capture_output=True,
        timeout=35,
        check=True,
    )
    return page_text(output.stdout.decode())


def verify(root):
    sample = pinned()
    db = sqlite3.connect(
        (root / "corpus.sqlite3").resolve().as_uri() + "?mode=ro", uri=True
    )
    if (
        db.execute("PRAGMA integrity_check").fetchall() != [("ok",)]
        or db.execute("PRAGMA foreign_key_check").fetchall()
    ):
        raise ValueError("database integrity")
    credits = [
        json.loads(line)
        for line in (root / "attribution.jsonl")
        .read_text(encoding="utf-8")
        .splitlines()
    ]
    db.row_factory = sqlite3.Row
    rows = db.execute("SELECT * FROM papers ORDER BY id").fetchall()
    total = 0
    chars = 0
    paths = {p.relative_to(root).as_posix() for p in (root / "pdf").glob("*.pdf")}
    if len(rows) != 150 or len(paths) != 150:
        raise ValueError("sample size")
    for row, credit in zip(rows, credits, strict=True):
        match_sample(row, sample[row["field"]][row["rank"]])
        pmc = row["pmcid"]
        if (
            row["path"] != f"pdf/{pmc}.pdf"
            or row["source"] != S3 + pmc + ".1/" + pmc + ".1.pdf"
        ):
            raise ValueError("invalid source")
        if any(
            row[k] != credit[k]
            for k in (
                "id",
                "title",
                "authors",
                "doi",
                "pmcid",
                "license",
                "source",
                "sha256",
            )
        ) or not re.fullmatch(
            r"https://creativecommons.org/licenses/by/\d+\.\d+/", credit["license_url"]
        ):
            raise ValueError("invalid attribution")
        paths.remove(row["path"])
        pages = check_pdf((root / row["path"]).read_bytes(), row)
        stored = db.execute(
            "SELECT page,text FROM pages WHERE paper_id=? ORDER BY page", (row["id"],)
        )
        if [(p["page"], p["text"]) for p in stored] != list(enumerate(pages, 1)):
            raise ValueError("extracted text mismatch")
        total += len(pages)
        chars += sum(map(len, pages))
    db.close()
    print(f"Verified {len(rows)} papers, {total} pages, {chars} characters")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    verify(parser.parse_args().root)
