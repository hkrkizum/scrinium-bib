import json
import os
import statistics
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / "crates/reference-runtime"))
sys.path.insert(0, str(HERE.parent / "specter52"))
import embedding
from compare import judgments, metrics, rank
from encode import FILE_SHA256, TOPICS, document, load_papers

base = Path(os.environ["E5_DIR"]).resolve()
m = embedding.Encoder(
    {
        "model": str(base / "model.onnx"),
        "tokenizer": str(base / "tokenizer.json"),
        "model_sha256": FILE_SHA256["e5/model_qint8_avx512_vnni.onnx"],
        "tokenizer_sha256": FILE_SHA256["e5/tokenizer.json"],
        "max_length": 512,
        "precision": "int8",
        "threads": 2,
        "batch": 1,
        "dimension": 384,
        "pooling": "mean",
    }
)

import numpy as np
import onnxruntime
import tokenizers

print(onnxruntime.__version__, tokenizers.__version__)
papers = load_papers(Path(os.environ["OA_DB"]).resolve())
topics = json.loads(TOPICS.read_text())
rel = judgments(papers, topics)
cases = [(l, t) for l in ["en", "ja"] for t in topics]
qs = ["query: " + t[l] for l, t in cases]
queries = np.array(m.encode(qs))
docs = [document(p, "passage") for p in papers]
sizes = [len(m.tokenizer.encode(d).ids) for d in docs]
natural = list(range(len(docs)))
bucket = [
    index
    for j in range(0, len(docs), 128)
    for index in sorted(natural[j : j + 128], key=lambda i: sizes[i])
]
for trial, order in enumerate([natural, natural, bucket]):
    if trial == 1:
        m.batch = 4
        m.tokenizer.enable_padding(pad_id=m.tokenizer.token_to_id("<pad>"))
    t = time.perf_counter()
    mat = np.array(m.encode([docs[i] for i in order]))[np.argsort(order)]
    scores = queries @ mat.T
    ranks = [
        rank(scores[i], [j for j, p in enumerate(papers) if p["field"] == top["field"]])
        for i, (lang, top) in enumerate(cases)
    ]
    print("trial", trial, "time", round(time.perf_counter() - t, 3))
    if trial == 0:
        ref, r0 = mat, ranks
    if trial == 1:
        r1 = ranks
    cos = (mat * ref).sum(axis=1) / (
        np.linalg.norm(mat, axis=1) * np.linalg.norm(ref, axis=1)
    )
    print(
        "vs single",
        "cos min/median",
        np.min(cos),
        np.median(cos),
        "identical top 10",
        sum(a == b for a, b in zip(r0, ranks)),
        "same top1",
        sum(a[0] == b[0] for a, b in zip(r0, ranks)),
    )
    for language in ["en", "ja"]:
        rows = [
            metrics(h, rel[top["id"]])
            for h, (l, top) in zip(ranks, cases)
            if l == language
        ]
        print(
            language,
            {k: round(statistics.mean(r[k] for r in rows), 4) for k in rows[0]},
        )
    if trial == 2:
        print("identical between b4 orders", sum(a == b for a, b in zip(r1, ranks)))
