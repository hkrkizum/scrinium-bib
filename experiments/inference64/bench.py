"""Run one offline worker against the OA150 documents and extracted pages."""

import argparse
import json
import os
import select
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


def response_line(proc, timeout=300):
    if not select.select([proc.stdout], [], [], timeout)[0]:
        proc.kill()
        proc.wait()
        raise TimeoutError("No response from worker")
    return proc.stdout.readline()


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


def profile(kind, batch):
    if not 1 <= batch <= 64 or (kind == "int8" and batch != 1):
        raise ValueError("dynamic INT8 must use a single input")
    return batch


def sweep(cap):
    sizes = [b for b in (1, 4, 8, 16) if b <= cap]
    for repeat in range(1, 4):
        for size in sizes if repeat % 2 else reversed(sizes):
            yield repeat, size


def agreement(left, right):
    pairs = list(zip(left, right, strict=True))
    return {
        "order": sum(a == b for a, b in pairs),
        "set": sum(set(a) == set(b) for a, b in pairs),
        "first": sum(a[0] == b[0] for a, b in pairs),
    }


def parity(rows, reference):
    if rows.shape != reference.shape:
        raise ValueError("bad control")
    a, b = rows.astype("float64"), reference.astype("float64")
    cos = (a * b).sum(axis=1) / (np.linalg.norm(a, axis=1) * np.linalg.norm(b, axis=1))
    if not np.isfinite(cos).all():
        raise ValueError("non-finite cosine")
    return {"min_cos": float(cos.min()), "max_abs": float(np.abs(a - b).max())}


def run(args):
    queries, docs, pdf, score = inputs(args.db)
    config = ref.setup(args.folder.resolve(), args.kind, args.threads)
    config["batch"] = profile(args.kind, args.batch)
    env = dict(
        os.environ,
        SCRINIUM_PROBE=args.backend or "",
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
            str(HERE.parents[1] / "crates/reference-runtime/embedding.py"),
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
            line = response_line(proc)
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

        if args.sweep:
            texts = [paper[len(paper) // 2] for paper in pdf[:16]]
            reference = None
            for repeat, size in sweep(args.batch):
                stamp = time.perf_counter()
                cpu = ref.cpu_ms(proc.pid)
                result = np.vstack([encode(group) for group in chunks(texts, size)])
                ms = ref.elapsed(stamp)
                used = ref.cpu_ms(proc.pid) - cpu
                if reference is None:
                    reference = result
                delta = parity(result, reference)
                emit(
                    stage="batch",
                    n=len(texts),
                    repeat=repeat,
                    requested=size,
                    ms=ms,
                    cpu_ms=used,
                    peak=ref.memory(proc.pid, "VmHWM"),
                    **delta,
                )
                if delta["min_cos"] <= 0.9999:
                    raise ValueError("inconsistent batch")
            proc.stdin.close()
            if proc.wait(timeout=30) != 0:
                raise ValueError("worker failed")
            return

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
            stats = parity(all_vectors, gold)
            emit(stage="parity", **stats)
            if stats["min_cos"] <= 0.9999:
                raise ValueError("incompatible vector space")
        if args.mixed:
            texts = [queries[0], queries[-1], docs[0], docs[1]] + [
                "passage: " + "a " * n for n in (10, 509, 510, 511)
            ]
            singles = np.vstack([encode([s]) for s in texts])
            mixed = np.vstack(
                [encode(batch) for batch in chunks(texts[::-1], args.batch)]
            )[::-1]
            stats = parity(mixed, singles)
            emit(stage="mixed", **stats)
            if stats["min_cos"] <= 0.9999:
                raise ValueError("batch order or padding")
        if args.sample:
            sample = timed([[paper[len(paper) // 2] for paper in pdf]], "pdf_middle")[0]
            emit(stage="pdf_middle_quality", **score(q @ sample.T))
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
    p.add_argument("--mixed", action="store_true")
    p.add_argument("--sample", action="store_true")
    p.add_argument("--pdf", action="store_true")
    p.add_argument("--sweep", action="store_true", help="only compare warm batch sizes")
    p.add_argument("--save", type=Path)
    p.add_argument("--reference", type=Path)
    run(p.parse_args())
