"""Compare lexical analysis and the fixed E5-small INT8 cache on the OA150 sample."""

import argparse
import csv
import json
import math
import shutil
import sqlite3
import struct
import subprocess
import tempfile
from collections import Counter
from contextlib import closing
from hashlib import sha256
from pathlib import Path
from statistics import mean

HERE = Path(__file__).resolve().parent
DOMAIN = HERE.parents[1] / "crates/reference-domain/src/lib.rs"
FIELDS = ("psychiatry", "machine_learning", "exercise")
SAMPLE = "9cf6029edcb4df80c4de17f701ebe1a79cf5b23041cd9cd005736db34ba54a03"
GENERATION = "861418b37164e8cda28d8c37aa900c99d6f2fee64b5953e16b79a65ddf3d42a0"


def brief(title, abstract):
    return f"{title} {abstract}".strip().encode()


def verify_sample(rows):
    digest = sha256()
    for pmcid, title, abstract in sorted(rows):
        digest.update(pmcid.encode() + b"\0" + sha256(brief(title, abstract)).digest())
    if digest.hexdigest() != SAMPLE:
        raise ValueError("Different title or abstract in this library")


def vector(data, checksum):
    if len(data) != 384 * 4 or sha256(data).digest() != checksum:
        raise ValueError("Bad cache checksum or dimension")
    if not math.isclose(math.hypot(*struct.unpack("<384f", data)), 1, abs_tol=1e-4):
        raise ValueError("Vector is not a unit vector")
    return data


def load(library, tmp):
    # Closed test copies only, never attach to the application or modify originals.
    for source, image in [
        (library, "library"),
        (Path(str(library) + ".vectors.sqlite3"), "cache"),
    ]:
        for suffix in ("-wal", "-journal"):
            if Path(str(source) + suffix).exists():
                raise ValueError("Close the test library first")
        shutil.copyfile(source, tmp / image)
    with (HERE.parent / "oa52/sample.csv").open(encoding="utf-8") as file:
        manifest = {r["pmcid"]: FIELDS.index(r["field"]) for r in csv.DictReader(file)}
    if Counter(manifest.values()) != Counter({i: 50 for i in range(3)}):
        raise ValueError("Wrong manifest")
    with closing(
        sqlite3.connect((tmp / "library").as_uri() + "?mode=ro&immutable=1", uri=True)
    ) as db:
        db.execute("pragma trusted_schema=off")
        db.execute(
            "attach database ? as cache",
            ((tmp / "cache").as_uri() + "?mode=ro&immutable=1",),
        )
        rows = db.execute(
            """SELECT m.value,w.title,d.abstract_text
               FROM works w JOIN work_details d ON d.work_id=w.id
               JOIN work_metadata m ON m.work_id=w.id AND m.name='pmcid'"""
        ).fetchall()
        if len(rows) != 150 or set(manifest) != {r[0] for r in rows}:
            raise ValueError("Wrong sample")
        verify_sample(rows)
        if db.execute(
            "SELECT count(*) FROM cache.selection WHERE generation=?", (GENERATION,)
        ).fetchone() != (1,):
            raise ValueError("One active E5-small INT8 generation is required")
        records = {}
        for pmcid, title, abstract in rows:
            text = brief(title, abstract)
            match = db.execute(
                """SELECT v.data,v.checksum FROM cache.vectors v
                   JOIN cache.selection s USING (owner,generation)
                   JOIN works w ON v.item='search:paper:'||w.id
                   JOIN work_metadata m ON w.id=m.work_id AND m.name='pmcid'
                   WHERE s.generation=? AND m.value=? AND v.fingerprint=?""",
                (GENERATION, pmcid, sha256(text).hexdigest()),
            ).fetchall()
            if len(match) != 1:
                raise ValueError("Stale, missing or ambiguous E5 vectors")
            records[pmcid] = struct.pack("<I", len(text)) + text + vector(*match[0])
    order = sorted(
        manifest, key=lambda key: sha256(("atlas57/" + key).encode()).digest()
    )
    return [manifest[key] for key in order], b"".join(records[key] for key in order)


def split(fields):
    counts = Counter()
    indices = []
    for field in fields:
        indices.append(counts[field] % 5)
        counts[field] += 1
    return [
        (
            target,
            fold,
            "".join(
                "." if i != fold else "I" if field == target else "E"
                for i, field in zip(indices, fields, strict=True)
            ),
        )
        for target in range(3)
        for fold in range(5)
    ]


def clustering(fields, groups):
    cells = Counter(zip(fields, groups, strict=True))
    topics, classes = Counter(groups), Counter(fields)
    purity = sum(max(cells[t, g] for t in classes) for g in topics) / len(fields)

    def pairs(c):
        return sum(n * (n - 1) // 2 for n in c.values())

    a, b = pairs(classes), pairs(topics)
    expected = a * b / math.comb(len(fields), 2)
    adjusted = (pairs(cells) - expected) / ((a + b) * 0.5 - expected)
    return {"ari": round(adjusted, 6), "purity": round(purity, 6)}


def ranking(fields, target, states, scores):
    candidates = []
    for field, status, score in zip(fields, states, scores, strict=True):
        if status != ".":
            if score != "-":
                raise ValueError("Score for training row")
            continue
        value = float(score)
        if not 0 <= value <= 1:
            raise ValueError("Invalid score")
        candidates.append((field == target, value))
    candidates.sort(key=lambda r: -r[1])
    labels = [v for v, _ in candidates]
    total = sum(labels)
    threshold = math.ceil(0.9 * total)
    cutoff = [i for i, hit in enumerate(labels, 1) if hit][threshold - 1]
    return {
        **{f"recall_{k}": sum(labels[:k]) / total for k in (20, 40, 60, 90)},
        "reviews_for_90pct": cutoff,
    }


def summarize(fields, tasks, output):
    lines = iter(output.splitlines())
    result = {}
    for name in ("tfidf", "e5_small_int8"):
        groups = list(map(int, next(lines).split()))
        scores = {label: [] for label in FIELDS}
        for target, _, states in tasks:
            scores[FIELDS[target]].append(
                ranking(fields, target, states, next(lines).split())
            )
        metrics = {"clustering": clustering(fields, groups)}
        scores["macro"] = [row for values in scores.values() for row in values]
        for label, rows in scores.items():
            metrics[label] = {
                key: round(mean(r[key] for r in rows), 6) for key in rows[0]
            }
        result[name] = metrics
    if next(lines, None) is not None:
        raise ValueError("Unexpected rows")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--library", type=Path)
    mode.add_argument("--timings", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as name:
        tmp = Path(name).resolve()
        lib = tmp / "libreference_domain.rlib"
        binary = tmp / "atlas"
        build = ["rustc", "--edition=2024", "-O"]
        subprocess.run(
            [
                *build,
                "--crate-name",
                "reference_domain",
                "--crate-type",
                "rlib",
                DOMAIN,
                "-o",
                lib,
            ],
            check=True,
        )
        subprocess.run(
            [
                *build,
                "--crate-name",
                "atlas",
                HERE / "probe.rs.in",
                "--extern",
                f"reference_domain={lib}",
                "-o",
                binary,
            ],
            check=True,
        )
        if args.timings:
            subprocess.run([binary, "--timings"], check=True)
            return
        fields, records = load(args.library, tmp)
        tasks = split(fields)
        labels = "".join(states + "\n" for _, _, states in tasks)
        output = subprocess.check_output([binary], input=records + labels.encode())
        print(json.dumps(summarize(fields, tasks, output.decode()), indent=2))


if __name__ == "__main__":
    main()
