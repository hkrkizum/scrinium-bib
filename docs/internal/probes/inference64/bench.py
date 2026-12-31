"""Run one offline worker against the OA150 documents and extracted pages."""

import argparse
import json
import os
import sqlite3
import statistics
import subprocess
import sys
import time
from contextlib import closing
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "search62"))
import measure as ref


def handshake(ready, expected):
    if ready.get("ready") is not True or ready.get("backend") != expected:
        raise ValueError("unexpected inference backend")


def fragments(text, width=504):
    for col in text.split("\x0c"):
        i = 0
        while i < len(col):
            if col[i].isspace():
                i += 1
                continue
            end = min(len(col), i + width)
            if end < len(col):
                end = next(
                    (
                        p
                        for p in range(end - 1, i + width * 3 // 4 - 1, -1)
                        if col[p].isspace()
                    ),
                    end,
                )
            yield col[i:end]
            if end >= len(col):
                break
            i = max(i + 1, end - width // 8)


def chunks(items, n):
    if n < 1:
        raise ValueError("invalid batch")
    for j in range(0, len(items), n):
        yield items[j : j + n]


def validate(rows, n):
    v = np.asarray(rows, dtype=np.float32)
    if v.shape != (n, 384) or not np.allclose(np.linalg.norm(v, axis=1), 1, atol=1e-5):
        raise ValueError("invalid batch output")
    return v


def inputs(path):
    papers = ref.load_papers(path)
    topics = json.loads(ref.TOPICS.read_text())
    labels = ref.judgments(papers, topics)
    queries = ["query: " + q[lang] for lang in ("en", "ja") for q in topics]
    abstracts = [ref.document(p, "passage") for p in papers]
    pdf = []
    with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)) as db:
        for p in papers:
            rows = db.execute(
                "select text from pages where paper_id=? order by page", (p["id"],)
            )
            pdf.append(["passage: " + s for row in rows for s in fragments(row[0])])
    if (len(papers), len(queries), sum(map(len, pdf))) != (150, 36, 21442):
        raise ValueError("unexpected OA corpus")

    def score(matrix):
        output = {}
        for j, lang in enumerate(("en", "ja")):
            rankings = []
            for k, topic in enumerate(topics):
                field = [
                    i for i, p in enumerate(papers) if p["field"] == topic["field"]
                ]
                hits = ref.rank(matrix[j * 18 + k], field)
                rankings.append(ref.metrics(hits, labels[topic["id"]]))
            output[lang] = {
                key: round(statistics.mean(r[key] for r in rankings), 6)
                for key in rankings[0]
            }
        return output

    return queries, abstracts, pdf, score


def run(args):
    queries, docs, pdf, score = inputs(args.db)
    config = ref.setup(args.folder.resolve(), args.kind, args.threads)
    config["batch"] = args.batch
    env = dict(
        os.environ,
        OPENBLAS_NUM_THREADS="1",
        TOKENIZERS_PARALLELISM="false",
        RTEN_NUM_THREADS=str(args.threads),
        RAYON_NUM_THREADS=str(args.threads),
        OMP_NUM_THREADS=str(args.threads),
    )
    cmd = (
        [str(args.binary.resolve()), "--candle-worker"]
        if args.binary
        else [
            sys.executable,
            "-I",
            "-B",
            "-u",
            str(HERE.parents[3] / "crates/scrinium-bib/embedding.py"),
        ]
    )

    def emit(**fields):
        print(
            json.dumps(
                dict(
                    engine=args.engine,
                    threads=args.threads,
                    batch=args.batch,
                    kind=args.kind,
                    **fields,
                )
            ),
            flush=True,
        )

    start = time.perf_counter()
    with subprocess.Popen(
        cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env
    ) as proc:

        def send(msg):
            proc.stdin.write(json.dumps(msg, ensure_ascii=False).encode() + b"\n")
            proc.stdin.flush()
            line = proc.stdout.readline()
            if not line:
                raise ValueError("worker exited")
            response = json.loads(line)
            if "error" in response:
                raise ValueError(response["error"])
            return response

        def encode(texts):
            return validate(send({"texts": texts})["vectors"], len(texts))

        ready = send(config)
        handshake(ready, args.backend or ("candle" if args.binary else "python-ort"))
        emit(
            stage="init",
            ms=ref.elapsed(start),
            rss=ref.memory(proc.pid, "VmRSS"),
            backend=ready.get("backend"),
        )
        times = []
        vectors = []
        for text in queries:
            t = time.perf_counter()
            vectors.append(encode([text])[0])
            times.append(ref.elapsed(t))
        q = np.asarray(vectors)
        emit(stage="query", first_ms=times[0], median_ms=statistics.median(times[1:]))

        def timed(groups, stage):
            stamp = time.perf_counter()
            cpu = ref.cpu_ms(proc.pid)
            result = []
            total = 0
            for j, group in enumerate(groups):
                blocks = [encode(batch) for batch in chunks(group, args.batch)]
                if not blocks:
                    raise ValueError("missing text")
                result.append(np.concatenate(blocks))
                total += len(group)
                if stage == "pdf" and (j == 0 or (j + 1) % 10 == 0):
                    print(j + 1, total, ref.elapsed(stamp), file=sys.stderr, flush=True)
            emit(
                stage=stage,
                n=total,
                ms=ref.elapsed(stamp),
                cpu_ms=ref.cpu_ms(proc.pid) - cpu,
                rss=ref.memory(proc.pid, "VmRSS"),
                peak=ref.memory(proc.pid, "VmHWM"),
            )
            return result

        papers = timed([docs], "papers")[0]
        all_vectors = np.vstack((papers, q))
        emit(stage="quality", **score(q @ papers.T))
        if args.save:
            np.save(args.save, all_vectors)
        if args.reference:
            gold = np.load(args.reference, allow_pickle=False)
            if gold.shape != all_vectors.shape:
                raise ValueError("bad control")
            a, b = all_vectors.astype("float64"), gold.astype("float64")
            distance = (a * b).sum(axis=1) / (
                np.linalg.norm(a, axis=1) * np.linalg.norm(b, axis=1)
            )
            emit(
                stage="parity",
                min_cos=float(distance.min()),
                max_abs=float(np.abs(a - b).max()),
            )
        if args.pdf:
            passages = timed(pdf, "pdf")
            scores = np.column_stack([(q @ paper.T).max(axis=1) for paper in passages])
            emit(stage="pdf_max", **score(scores))
        proc.stdin.close()
        if proc.wait(timeout=30) != 0:
            raise ValueError("worker failed")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("engine")
    p.add_argument("kind", choices=["candle", "fp32", "int8"])
    p.add_argument("db", type=Path)
    p.add_argument("folder", type=Path)
    p.add_argument("--backend")
    p.add_argument("--binary", type=Path)
    p.add_argument("--threads", type=int, default=2)
    p.add_argument("--batch", type=int, default=4)
    p.add_argument("--pdf", action="store_true")
    p.add_argument("--save", type=Path)
    p.add_argument("--reference", type=Path)
    run(p.parse_args())
