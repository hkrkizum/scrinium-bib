"""Optional CPU-only comparison. Read only local, publisher-matched files."""

import argparse
import hashlib
import json
import resource
import statistics
import time
from collections import Counter, defaultdict
from pathlib import Path

from probe import Index, corpus, evaluate, load_cases, means, top

# intfloat/multilingual-e5-small 614241f622f53c4eeff9890bdc4f31cfecc418b3, onnx/
FILES = {
    "int8": "model_qint8_avx512_vnni.onnx",
    "fp32": "model.onnx",
}
DIGESTS = {
    FILES["int8"]: "dd476dd0c2514e9b9be83aeb3853fac0763e0bdf4a71645407587d77c48a2d88",
    FILES["fp32"]: "ca456c06b3a9505ddfd9131408916dd79290368331e7d76bb621f1cba6bc8665",
    "tokenizer.json": "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39",
}


def verified(path):
    with path.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    if DIGESTS.get(path.name) != digest:
        raise ValueError(f"Unexpected file: {path.name}")
    return str(path)


def fuse(lexical, dense):
    # Each input is grouped by work. Retain the better-ranked page,
    # with a lexical preference at the same rank.
    scores = Counter()
    pages = {}
    for source, hits in enumerate((lexical, dense)):
        for rank, (work, page) in enumerate(hits, 1):
            scores[work] += 1 / (60 + rank)
            pages[work] = min(pages.get(work, (rank + 1,)), (rank, source, page))
    return top((value, w, pages[w][2]) for w, value in scores.items())


def ms(start):
    return round((time.perf_counter_ns() - start) / 1e6, 4)


def memory():
    return round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024, 2)


def benchmark(folder, kind, size):
    result = {"type": kind, "works": size}
    start = time.perf_counter_ns()
    tokenizer_path = verified(folder / "tokenizer.json")
    weights = verified(folder / FILES[kind])
    result["verify_ms"] = ms(start)
    start = time.perf_counter_ns()
    import numpy as np
    import onnxruntime as ort
    from tokenizers import Tokenizer

    result["import_ms"] = ms(start)
    result["before_load_peak_mib"] = memory()
    start = time.perf_counter_ns()
    tokenizer = Tokenizer.from_file(tokenizer_path)
    tokenizer.enable_truncation(max_length=512)
    tokenizer.no_padding()
    options = ort.SessionOptions()
    options.intra_op_num_threads = 1
    options.inter_op_num_threads = 1
    model = ort.InferenceSession(weights, options, providers=["CPUExecutionProvider"])
    result["load_ms"] = ms(start)
    result["loaded_peak_mib"] = memory()
    names = [entry.name for entry in model.get_inputs()]

    def encode(text):
        tokens = tokenizer.encode(text)
        inputs = {
            "input_ids": tokens.ids,
            "token_type_ids": tokens.type_ids,
            "attention_mask": tokens.attention_mask,
        }
        batch = {k: np.array([inputs[k]], dtype=np.int64) for k in names}
        states = model.run(None, batch)[0]
        if states.shape != (1, len(tokens.ids), 384):
            raise ValueError(f"Unexpected tensor shape: {states.shape}")
        vector = states[0, batch["attention_mask"][0].astype(bool)].mean(axis=0)
        norm = np.linalg.norm(vector)
        if not np.isfinite(norm) or norm <= 0:
            raise ValueError("Invalid vector")
        return vector / norm

    rows = list(corpus(size))
    start = time.perf_counter_ns()
    cpu = time.process_time_ns()
    matrix = np.empty((len(rows), 384), dtype=np.float32)
    for i, (_, _, text) in enumerate(rows):
        matrix[i] = encode("passage: " + text)
        if i == 0:
            result["first_passage_ms"] = ms(start)
    result["embed_ms"] = ms(start)
    result["embed_cpu_ms"] = round((time.process_time_ns() - cpu) / 1e6, 4)
    result["vector_bytes"] = matrix.nbytes

    lexical = Index(rows)
    scores = {"dense": defaultdict(list), "rrf": defaultdict(list)}
    durations = []
    for turn in range(6):
        for group, query, truth in load_cases():
            start = time.perf_counter_ns()
            sims = matrix @ encode("query: " + query)
            dense = top((sim, *row[:2]) for row, sim in zip(rows, sims, strict=True))
            if turn:
                durations.append(ms(start))
            else:
                combined = fuse(lexical.search(query, "bm25"), dense)
                scores["dense"][group].append(evaluate(dense, truth))
                scores["rrf"][group].append(evaluate(combined, truth))
    result["query_median_ms"] = round(statistics.median(durations), 4)
    result["query_p95_ms"] = sorted(durations)[56]
    result["peak_mib"] = memory()
    for method, groups in scores.items():
        result[method] = {
            "all": means([s for values in groups.values() for s in values]),
            "groups": {g: means(v) for g, v in groups.items()},
        }
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("kind", choices=FILES)
    parser.add_argument("size", type=int, choices=(100, 200))
    args = parser.parse_args()
    print(json.dumps(benchmark(args.folder, args.kind, args.size)))
