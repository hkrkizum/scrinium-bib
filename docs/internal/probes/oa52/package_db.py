"""Combine the fixed OA sample, page text, relevance labels and CPU vectors."""

import argparse
import json
import sqlite3
import tempfile
from contextlib import closing
from pathlib import Path

DIM = {"specter2": 768, "e5-int8": 384, "e5-fp32": 384}
ROLES = {("specter2", "document")} | {
    (m, r) for m in ("e5-int8", "e5-fp32") for r in ("query", "passage")
}


def verify_embedding(source, work, pmc, model, role, dim, buf):
    if (
        source.get(work) != pmc
        or (model, role) not in ROLES
        or DIM[model] != dim
        or len(buf) != dim * 4
    ):
        raise ValueError("Wrong work, model, role or vector size")


def index_labels(papers, topic):
    keys = topic["relevant"]
    if (
        not keys
        or len(set(keys)) != len(keys)
        or any(pmc not in papers or papers[pmc][1] != topic["field"] for pmc in keys)
    ):
        raise ValueError("Invalid within-field label")
    return [(topic["id"], papers[pmc][0]) for pmc in keys]


def read(path):
    return sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)


def combine(db, src, root):
    db.executescript("""
    PRAGMA foreign_keys=ON;
    CREATE TABLE credits(paper_id INTEGER PRIMARY KEY REFERENCES papers(id), details TEXT NOT NULL);
    CREATE TABLE topics(topic TEXT PRIMARY KEY, field TEXT NOT NULL, en TEXT NOT NULL, ja TEXT NOT NULL, criteria_ja TEXT NOT NULL);
    CREATE TABLE relevant(topic TEXT REFERENCES topics, paper_id INTEGER REFERENCES papers(id), PRIMARY KEY(topic,paper_id));
    CREATE TABLE embeddings(paper_id INTEGER REFERENCES papers(id),model TEXT,role TEXT,pmcid TEXT,input_sha256 TEXT,dimensions INTEGER,vector BLOB NOT NULL,PRIMARY KEY(model,role,paper_id));
    CREATE TABLE embedding_runs(model TEXT,role TEXT,metadata TEXT,PRIMARY KEY(model,role));
    CREATE TABLE query_embeddings(topic TEXT REFERENCES topics,lang TEXT,model TEXT,query TEXT,input_sha256 TEXT,dimensions INTEGER,vector BLOB NOT NULL,PRIMARY KEY(topic,lang,model));
    """)
    indexed = {}
    pmcs = {}
    hashes = {}
    for work, pmc, field, digest in db.execute(
        "SELECT id,pmcid,field,sha256 FROM papers"
    ):
        indexed[pmc] = (work, field)
        pmcs[work] = pmc
        hashes[work] = digest
    if len(indexed) != 150 or len(pmcs) != 150:
        raise ValueError("Expected the full sample")
    for line in (root / "attribution.jsonl").read_text(encoding="utf-8").splitlines():
        info = json.loads(line)
        if info["sha256"] != hashes[info["id"]] or info["pmcid"] != pmcs[info["id"]]:
            raise ValueError("Credits file does not match PDF")
        db.execute("INSERT INTO credits VALUES(?,?)", (info["id"], line))
    topics = Path(__file__).resolve().parents[1] / "specter52" / "topics.json"
    queries = {}
    for t in json.loads(topics.read_text(encoding="utf-8")):
        db.execute(
            "INSERT INTO topics VALUES (?,?,?,?,?)",
            tuple(t[k] for k in ("id", "field", "en", "ja", "criteria_ja")),
        )
        db.executemany("INSERT INTO relevant VALUES (?,?)", index_labels(indexed, t))
        for lang in ("en", "ja"):
            queries[t["id"], lang] = t[lang]
    for row in src.execute(
        "SELECT paper_id,model,role,pmcid,input_sha256,dimensions,vector FROM embeddings"
    ):
        work, model, role, pmc, _, dim, vector = row
        verify_embedding(pmcs, work, pmc, model, role, dim, vector)
        db.execute("INSERT INTO embeddings VALUES (?,?,?,?,?,?,?)", row)
    for row in src.execute(
        "SELECT topic,lang,model,query,input_sha256,dimensions,vector FROM query_embeddings"
    ):
        topic, lang, model, query, _, dim, vector = row
        if (
            queries.get((topic, lang)) != query
            or DIM.get(model) != dim
            or len(vector) != dim * 4
        ):
            raise ValueError("Query does not match model or topic")
        db.execute("INSERT INTO query_embeddings VALUES (?,?,?,?,?,?,?)", row)
    db.executemany(
        "INSERT INTO embedding_runs VALUES(?,?,?)",
        src.execute("SELECT model,role,metadata FROM embedding_runs"),
    )
    if any(
        db.execute(f"SELECT count(*) FROM {table}").fetchone()[0] != expected
        for table, expected in [
            ("credits", 150),
            ("embeddings", len(ROLES) * 150),
            ("topics", 18),
            ("query_embeddings", len(queries) * len(DIM)),
        ]
    ):
        raise ValueError("Missing metadata, vectors or topics")
    if (
        db.execute("PRAGMA integrity_check").fetchall() != [("ok",)]
        or db.execute("PRAGMA foreign_key_check").fetchall()
    ):
        raise ValueError("Inconsistent database")
    db.commit()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    root = parser.parse_args().root
    out = root / "evaluation.sqlite3"
    if out.exists():
        raise FileExistsError(out)
    with tempfile.TemporaryDirectory(dir=root) as temp:
        copy = Path(temp) / out.name
        with closing(sqlite3.connect(copy)) as db:
            with closing(read(root / "corpus.sqlite3")) as source:
                source.backup(db)
            with closing(read(root / "embeddings.sqlite3")) as src:
                combine(db, src, root)
        copy.rename(out)
    print(out)


if __name__ == "__main__":
    main()
