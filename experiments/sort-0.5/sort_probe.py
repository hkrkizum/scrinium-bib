"""Measure experimental ORDER BY queries on an in-memory v0.5.0 schema."""

import argparse
import pathlib
import random
import sqlite3
import statistics
import time
from contextlib import closing


def measure(db, queries):
    runs = {}
    ids = {}
    for name, sql in queries.items():
        print(name, [x[3] for x in db.execute("explain query plan " + sql)], flush=True)
        result = db.execute(sql).fetchall()
        assert len(result) == len(set(result)) == 100000
        ids[name] = result
        runs[name] = []
    rng = random.Random(17)
    for n in range(30):
        names = list(queries)
        rng.shuffle(names)
        for name in names:
            start = time.perf_counter_ns()
            result = db.execute(queries[name]).fetchall()
            duration = (time.perf_counter_ns() - start) / 1e6
            assert ids[name] == result
            runs[name].append(duration)
            del result
    for name, items in runs.items():
        print(
            name,
            f"median={statistics.median(items):.1f} p95={sorted(items)[28]:.1f} ms",
        )
    return ids


def run(db, source):
    db.execute("PRAGMA temp_store=MEMORY")
    for file in ("schema", "labels", "attachments", "search_index"):
        db.executescript(
            (source / "crates/reference-storage/src" / (file + ".sql"))
            .read_text()
            .split("CREATE VIRTUAL TABLE")[0]
        )
    db.executescript("""
    WITH RECURSIVE ids(i) AS (VALUES (1) UNION ALL SELECT i+1 FROM ids WHERE i<100000)
    INSERT INTO works SELECT i, printf('key%06d',i), 'journal', printf('Title %06d',i*3037%100000),
    CASE WHEN i%13<>0 THEN 1990+i%35 END, printf('Journal %04d', i*137%1500),NULL FROM ids;
    INSERT INTO authors SELECT id,0,printf('Family %05d',id*73%10000),'Alex',NULL FROM works;
    """)
    print("SQLite", sqlite3.sqlite_version, flush=True)
    queries = {
        k: "select w.id from works w order by w." + k + ", w.id"
        for k in (
            "title",
            "title DESC",
            "year DESC NULLS LAST",
            "year ASC NULLS LAST",
            "container_title",
        )
    }
    queries["author"] = (
        "select w.id from works w left join authors a on a.work_id=w.id and a.position=0 order by coalesce(a.organization,trim(a.family || ' ' || a.given_name)) nulls last,w.id"
    )
    results = measure(db, queries)
    db.execute("create index trial_container on works(container_title,id)")
    db.execute("create table trial_lead(work_id integer primary key, lead text)")
    db.execute(
        "insert into trial_lead select work_id, coalesce(organization,trim(family || ' ' || given_name)) from authors where position=0"
    )
    db.execute("create index trial_author on trial_lead(lead,work_id)")
    tuned = measure(
        db,
        {
            "container_title": queries["container_title"],
            "author": "select work_id from trial_lead order by lead nulls last, work_id",
        },
    )
    assert all(results[k] == tuned[k] for k in tuned)
    print("Both alternative queries returned identical IDs and order")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=pathlib.Path, help="Root of a v0.5.0 checkout")
    args = parser.parse_args()
    with closing(sqlite3.connect(":memory:")) as connection:
        run(connection, args.source)
