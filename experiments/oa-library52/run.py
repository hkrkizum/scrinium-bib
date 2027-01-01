"""Build a new, verified Scrinium full backup of the pinned OA sample."""

import argparse
import hashlib
import json
import os
import re
import sqlite3
import subprocess
import sys
import tempfile
from contextlib import closing
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
sys.path.insert(0, str(HERE.parent / "oa52"))
import corpus


def checked_target(root, destination):
    parent = destination.parent.resolve(strict=True)
    target = parent / destination.name
    if os.path.lexists(target) or target.is_relative_to(root.resolve(strict=True)):
        raise ValueError("Choose an unused destination outside the source corpus")
    return target


def checked_article(root, row, credit):
    pmc = row["pmcid"]
    if not re.fullmatch("PMC[0-9]+", pmc) or row["path"] != f"pdf/{pmc}.pdf":
        raise ValueError("Invalid PMC source")
    if (
        row["source"] != f"{corpus.S3}{pmc}.1/{pmc}.1.pdf"
        or credit["article"] != f"https://doi.org/{row['doi']}"
        or row["license"] != "CC BY"
        or not re.fullmatch(
            r"https://creativecommons.org/licenses/by/[34]\.0/", credit["license_url"]
        )
    ):
        raise ValueError(f"Unexpected attribution for {pmc}")
    for key, value in row.items():
        if key not in ("keywords", "mesh", "abstract") and credit.get(key) != value:
            raise ValueError(f"Mismatched attribution for {pmc}: {key}")
    path = root / row["path"]
    if (
        path.parent.is_symlink()
        or path.is_symlink()
        or not path.is_file()
        or path.stat().st_size != row["bytes"]
    ):
        raise ValueError(f"Missing or unexpected PDF for {pmc}")
    with path.open("rb") as file:
        if hashlib.file_digest(file, "sha256").hexdigest() != row["sha256"]:
            raise ValueError(f"PDF digest mismatch for {pmc}")
    return {
        **row,
        "mesh": json.loads(row["mesh"]),
        "keywords": json.loads(row["keywords"]),
        "license_url": credit["license_url"],
        "copyright": credit["copyright"],
        "notice": credit["notice"],
        "article": credit["article"],
    }


def articles(root):
    sample = corpus.pinned()
    with (root / "attribution.jsonl").open(encoding="utf-8") as stream:
        credits = [json.loads(line) for line in stream]
    uri = (root / "corpus.sqlite3").as_uri() + "?mode=ro&immutable=1"
    with closing(sqlite3.connect(uri, uri=True)) as db:
        db.execute("PRAGMA trusted_schema=OFF")
        db.row_factory = sqlite3.Row
        rows = db.execute("SELECT * FROM papers ORDER BY id").fetchall()
    if len(rows) != 150:
        raise ValueError("Incomplete sample")
    result = []
    for row, credit in zip(rows, credits, strict=True):
        corpus.match_sample(row, sample[row["field"]][row["rank"]])
        result.append(checked_article(root, dict(row), credit))
    if len({row["pmcid"] for row in result}) != len(rows):
        raise ValueError("Repeated work")
    return result


def compiler():
    # Use the same dependency graph and exact lockfile as the application.
    output = subprocess.check_output(
        [
            "cargo",
            "build",
            "--locked",
            "--lib",
            "-p",
            "reference-storage",
            "--message-format=json-render-diagnostics",
        ],
        cwd=REPO,
        text=True,
    )
    artifacts = {}
    search = set()
    for line in output.splitlines():
        event = json.loads(line)
        if event["reason"] == "compiler-artifact":
            for file in event["filenames"]:
                search.add(Path(file).parent)
                if file.endswith(".rlib"):
                    artifacts[event["target"]["name"]] = Path(file)
    command = [
        "rustc",
        "--edition=2024",
        "--crate-name",
        "oa_library",
        "-Funsafe_code",
        "-Dwarnings",
        HERE / "probe.rs.in",
    ]
    for path in sorted(search):
        command.extend(["-L", f"dependency={path}"])
    for name in [
        "reference_storage",
        "reference_application",
        "reference_domain",
        "serde",
        "serde_json",
        "sha2",
    ]:
        command.extend(["--extern", f"{name}={artifacts[name]}"])
    return command


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    root = args.corpus.resolve(strict=True)
    target = checked_target(root, args.destination)
    data = articles(root)
    with tempfile.TemporaryDirectory(dir=target.parent, prefix=".oa-") as folder:
        work = Path(folder)
        command = compiler()
        binary = work / ("build-oa.exe" if os.name == "nt" else "build-oa")
        subprocess.run([*command, "--test", "-o", binary], check=True)
        subprocess.run([binary], check=True)
        subprocess.run([*command, "-o", binary], check=True)
        subprocess.run(
            [binary, root, work],
            input=json.dumps(data).encode("ascii"),
            check=True,
        )
        (work / "backup").rename(checked_target(root, target))


if __name__ == "__main__":
    main()
