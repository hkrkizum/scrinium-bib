"""Offline Linux comparison of the production worker protocols on OA150."""

import argparse
import json
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "specter52"))
from compare import judgments, metrics, rank
from encode import FILE_SHA256, REVISIONS, TOPICS, document, load_papers

SAFE_HASH = "1a55775f53449dac10a2bcbc312469fac40b96d53198c407081a831f81c98477"


def setup(folder, kind, threads):
    weights = {
        "candle": "model.safetensors",
        "fp32": "model.onnx",
        "int8": "model_qint8_avx512_vnni.onnx",
    }[kind]
    return {
        "name": "intfloat/multilingual-e5-small",
        "revision": REVISIONS["e5"],
        "candle": kind == "candle",
        "model": str(folder / weights),
        "tokenizer": str(folder / "tokenizer.json"),
        "model_sha256": SAFE_HASH if kind == "candle" else FILE_SHA256["e5/" + weights],
        "tokenizer_sha256": FILE_SHA256["e5/tokenizer.json"],
        "dimension": 384,
        "precision": "int8" if kind == "int8" else "fp32",
        "max_length": 512,
        "pooling": "mean",
        "normalization": "l2",
        "distance": "cosine",
        "query_prefix": "query: ",
        "passage_prefix": "passage: ",
        "recommendation_prefix": "query: ",
        "threads": threads,
        "batch": 1,
    }


def memory(pid, key):
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        if line.startswith(key + ":"):
            return round(int(line.split()[1]) / 1024, 2)
    raise ValueError(key)


def cpu_ms(pid):
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) * 1000 / os.sysconf("SC_CLK_TCK")


def elapsed(t):
    return round((time.perf_counter() - t) * 1000, 3)


def measure(kind, args, inputs, queries):
    worker = HERE.parents[3] / "crates/reference-runtime/embedding.py"
    cmd = (
        [args.binary, "--candle-worker"]
        if kind == "candle"
        else [sys.executable, "-I", "-B", "-u", worker]
    )
    env = dict(
        os.environ, RAYON_NUM_THREADS=str(args.threads), TOKENIZERS_PARALLELISM="false"
    )
    stats = {"model": kind, "threads": args.threads}
    start = time.perf_counter()
    with subprocess.Popen(
        cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env
    ) as proc:

        def send(request):
            proc.stdin.write(json.dumps(request, ensure_ascii=False).encode() + b"\n")
            proc.stdin.flush()
            result = json.loads(proc.stdout.readline())
            if "error" in result:
                raise RuntimeError(result["error"])
            return result

        def encode(text):
            return send({"texts": [text]})["vectors"][0]

        if not send(setup(args.folder.resolve(), kind, args.threads))["ready"]:
            raise RuntimeError("Worker startup failed")
        stats["startup_ms"] = elapsed(start)
        stats["loaded_mib"] = memory(proc.pid, "VmRSS")
        prompts, timings = [], []
        for query in queries:
            t = time.perf_counter()
            prompts.append(encode(query))
            timings.append(elapsed(t))
        stats["first_query_ms"] = timings[0]
        stats["warm_p50_ms"] = statistics.median(timings[1:])
        t = time.perf_counter()
        cpu = cpu_ms(proc.pid)
        papers = [encode(text) for text in inputs]
        stats["index_ms"] = elapsed(t)
        stats["index_cpu_ms"] = cpu_ms(proc.pid) - cpu
        stats["peak_mib"] = memory(proc.pid, "VmHWM")
        stats["final_mib"] = memory(proc.pid, "VmRSS")
        proc.stdin.close()
        if proc.wait(timeout=30) != 0:
            raise RuntimeError("Worker failure")
    vectors = np.asarray(papers + prompts, dtype=np.float64)
    if vectors.shape != (len(inputs) + len(queries), 384) or not np.allclose(
        np.linalg.norm(vectors, axis=1), 1, atol=1e-5
    ):
        raise ValueError("Invalid embeddings")
    return stats, vectors


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("binary", "folder", "corpus"):
        parser.add_argument(key, type=Path)
    parser.add_argument("--threads", type=int, default=2)
    parser.add_argument("--order", nargs=3, default=["fp32", "candle", "int8"])
    args = parser.parse_args()
    if sorted(args.order) != ["candle", "fp32", "int8"]:
        raise ValueError("Expected all three encoders")
    papers = load_papers(args.corpus)
    topics = json.loads(TOPICS.read_text())
    relevant = judgments(papers, topics)
    assert len(papers) == 150 and len(topics) == 18
    cases = [(lang, t) for lang in ("en", "ja") for t in topics]
    inputs = [document(p, "passage") for p in papers]
    queries = ["query: " + t[lang] for lang, t in cases]
    data, ranks = {}, {}
    for kind in args.order:
        result, vectors = measure(kind, args, inputs, queries)
        data[kind] = vectors
        scores = vectors[150:] @ vectors[:150].T
        ranks[kind] = []
        for lang in ("en", "ja"):
            rows = []
            for i, (group, topic) in enumerate(cases):
                if group != lang:
                    continue
                pool = [j for j, p in enumerate(papers) if p["field"] == topic["field"]]
                assert len(pool) == 50
                hits = rank(scores[i], pool)
                ranks[kind].append(hits)
                rows.append(metrics(hits, relevant[topic["id"]]))
            result[lang] = {
                key: statistics.mean(row[key] for row in rows) for key in rows[0]
            }
        print(json.dumps(result), flush=True)
    for kind in ("candle", "int8"):
        base, v = data["fp32"], data[kind]
        cosine = (base * v).sum(axis=1) / (
            np.linalg.norm(base, axis=1) * np.linalg.norm(v, axis=1)
        )
        identical = sum(a == b for a, b in zip(ranks["fp32"], ranks[kind], strict=True))
        print(
            json.dumps(
                {
                    "model": kind,
                    "cosine_min": cosine.min().item(),
                    "max_abs": np.abs(base - v).max().item(),
                    "identical_top10": identical,
                }
            )
        )
        if kind == "candle" and cosine.min() < 0.9999:
            raise ValueError("Candle numerical mismatch")


if __name__ == "__main__":
    main()
