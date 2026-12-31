"""Rank real OA articles by title and abstract; labels do not enter the index."""

import argparse
import json
import math
import re
import statistics
import time
import unicodedata
from collections import Counter, defaultdict
from contextlib import closing
from pathlib import Path

import numpy as np

from encode import (
    ALL_MODELS,
    MODELS,
    TOPICS,
    digest,
    dimensions,
    document,
    load_papers,
    ms,
    peak,
    question,
    read_only,
    stats,
)

SPARSE = ("bm25", "tfidf", "lsa")


def models(extended):
    return ALL_MODELS if extended else MODELS


def tokens(text):
    text = unicodedata.normalize("NFKC", text).casefold()
    for word in re.findall(r"[a-z0-9]+|[\u3040-\u30ff\u4e00-\u9fff]+", text):
        if word.isascii() or len(word) == 1:
            yield word
        else:
            for i in range(len(word) - 1):
                yield word[i : i + 2]


def normalize(matrix):
    norms = np.linalg.norm(matrix, axis=-1, keepdims=True)
    return matrix / np.where(norms > 0, norms, 1)


class Lexical:
    def __init__(self, texts, dimensions=64):
        counts = [Counter(tokens(text)) for text in texts]
        self.words = {word: i for i, word in enumerate(sorted(set().union(*counts)))}
        tf = np.zeros((len(texts), len(self.words)))
        for row, record in enumerate(counts):
            for term, freq in record.items():
                tf[row, self.words[term]] = freq
        lengths = tf.sum(axis=1)
        df = (tf > 0).sum(axis=0)
        bias = 1.2 * (0.25 + 0.75 * lengths / lengths.mean())
        self.bm = (
            np.log((1 + len(texts)) / (df + 0.5)) * tf * 2.2 / (tf + bias[:, None])
        )
        self.idf = 1 + np.log((1 + len(texts)) / (df + 1))
        self.tfidf = normalize(tf * self.idf)
        _, _, vt = np.linalg.svd(self.tfidf, full_matrices=False)
        self.projection = vt[:dimensions].T.copy()
        self.lsa = normalize(self.tfidf @ self.projection)

    def scores(self, method, text):
        counts = Counter(self.words[w] for w in tokens(text) if w in self.words)
        if not counts:
            return np.full(len(self.bm), -np.inf)
        idx = list(counts.keys())
        if method == "bm25":
            scores = self.bm[:, idx].sum(axis=1)
        else:
            query = normalize(self.idf[idx] * np.array(list(counts.values())))
            if method == "lsa":
                return self.lsa @ normalize(query @ self.projection[idx])
            scores = self.tfidf[:, idx] @ query
        return np.where(scores > 0, scores, -np.inf)


def rank(scores, allowed, limit=10):
    return sorted(
        (i for i in allowed if np.isfinite(scores[i])), key=lambda i: (-scores[i], i)
    )[:limit]


def euclidean(matrix, query):
    # Ranking by negative squared Euclidean distance.
    delta = matrix - query
    return -np.einsum("ij,ij->i", delta, delta)


def fuse(*rankings):
    scores = Counter()
    for ranking in rankings:
        for i, p in enumerate(ranking, 1):
            scores[p] += 1 / (60 + i)
    return sorted(scores, key=lambda i: (-scores[i], i))[:10]


def metrics(hits, relevant):
    if not relevant:
        raise ValueError("No positive articles")
    gain = [int(i in relevant) for i in hits[:10]]
    discount = [1 / math.log2(i + 2) for i in range(10)]
    return {
        "hit1": gain[0] if gain else 0,
        "r10": sum(gain) / len(relevant),
        "ndcg10": sum(x * w for x, w in zip(gain, discount, strict=False))
        / sum(discount[: len(relevant)]),
    }


def neighbors(groups):
    graph = defaultdict(set)
    for group in groups:
        for p in group:
            graph[p].update(group - {p})
    return graph


def vector(row, text, expected):
    if row["input_sha256"] != digest(text) or row["dimensions"] != expected:
        raise ValueError("Stale or incompatible embeddings")
    array = np.frombuffer(row["vector"], dtype="<f4")
    if (
        len(array) != expected
        or not np.all(np.isfinite(array))
        or np.linalg.norm(array) == 0
    ):
        raise ValueError("Invalid vector")
    return array


def read_vectors(path, papers, topics, extended=False):
    dense = {}
    prompts = {}
    details = {}
    with closing(read_only(path)) as db:
        runs = {
            (r["model"], r["role"]): json.loads(r["metadata"])
            for r in db.execute("SELECT * FROM embedding_runs")
        }
        for model in models(extended):
            width = dimensions(model)
            roles = ["document"] if model == "specter2" else ["query", "passage"]
            details[model] = {}
            for role in roles:
                rows = list(
                    db.execute(
                        "SELECT * FROM embeddings WHERE model=? AND role=? ORDER BY paper_id",
                        (model, role),
                    )
                )
                matrix = []
                for row, p in zip(rows, papers, strict=True):
                    if (row["paper_id"], row["pmcid"]) != (p["id"], p["pmcid"]):
                        raise ValueError("Corpus and embeddings disagree")
                    matrix.append(vector(row, document(p, role), width))
                dense[model, role] = np.stack(matrix)
                details[model][role] = runs[model, role]
            for lang in ("en", "ja"):
                role = "short_" + lang
                details[model][role] = runs[model, role]
                if runs[model, role]["topics_sha256"] != digest(
                    TOPICS.read_text(encoding="utf-8")
                ):
                    raise ValueError("Topics changed after encoding")
                rows = {
                    r["topic"]: r
                    for r in db.execute(
                        "SELECT * FROM query_embeddings WHERE model=? AND lang=?",
                        (model, lang),
                    )
                }
                for t in topics:
                    row = rows[t["id"]]
                    if row["query"] != t[lang]:
                        raise ValueError("Query and embeddings disagree")
                    prompts[t["id"], lang, model] = vector(
                        row, question(model, t[lang]), width
                    )
    return dense, prompts, details


class Index:
    def __init__(self, texts, dense, prompts):
        self.texts = texts
        self.lexical = Lexical(texts)
        self.dense = dense
        self.prompts = prompts

    def score(self, method, seed):
        article = isinstance(seed, int)
        if method in SPARSE:
            return self.lexical.scores(method, self.texts[seed] if article else seed[2])
        specter = method == "specter2"
        role = "document" if specter else "query" if article else "passage"
        matrix = self.dense[method, role]
        query = matrix[seed] if article else self.prompts[seed[0], seed[1], method]
        return euclidean(matrix, query) if specter else matrix @ query

    def search(self, seed, allowed, times, extended=False):
        rankings = {}
        dense = models(extended)
        combined = dense if extended else ("specter2", "e5-int8")
        for method in (*SPARSE, *dense, *("rrf-" + m for m in combined)):
            cpu = time.process_time_ns()
            start = time.perf_counter_ns()
            if method.startswith("rrf-"):
                rankings[method] = fuse(
                    rankings["bm25"], rankings[method.removeprefix("rrf-")]
                )
            else:
                rankings[method] = rank(self.score(method, seed), allowed)
            times[method].append((ms(start), (time.process_time_ns() - cpu) / 1e6))
        return rankings


GENERIC = {
    "humans",
    "animals",
    "male",
    "female",
    "child",
    "adolescent",
    "adolescents",
    "adult",
    "young adult",
    "middle aged",
    "aged",
    "older adults",
    "aged, 80 and over",
    "mice",
    "rats",
    "rats, wistar",
    "mice, inbred c57bl",
    "artificial intelligence",
    "machine learning",
    "exercise",
}


def descriptor_groups(labels, pool):
    postings = defaultdict(set)
    for i in pool:
        for word in labels[i] - GENERIC:
            postings[word].add(i)
    return [ids for ids in postings.values() if 2 <= len(ids) <= 5]


def read_labels(path):
    with closing(read_only(path)) as db:
        return [
            {x.strip().casefold() for col in row for x in json.loads(col) if x.strip()}
            for row in db.execute("SELECT keywords,mesh FROM papers ORDER BY id")
        ]


def judgments(papers, topics):
    lookup = {p["pmcid"]: i for i, p in enumerate(papers)}
    groups = {}
    for topic in topics:
        relevant = {lookup[pmc] for pmc in topic["relevant"]}
        if any(papers[i]["field"] != topic["field"] for i in relevant):
            raise ValueError("Judgment outside field")
        if (
            len(relevant) < 2
            or len(relevant) != len(topic["relevant"])
            or topic["id"] in groups
        ):
            raise ValueError("Duplicate or incomplete judgment")
        groups[topic["id"]] = relevant
    return groups


def cases(papers, topics, labels):
    fields = defaultdict(set)
    for i, p in enumerate(papers):
        fields[p["field"]].add(i)
    judged = judgments(papers, topics)
    for t in topics:
        for lang in ("en", "ja"):
            yield (
                "short_" + lang,
                t["field"],
                (t["id"], lang, t[lang]),
                fields[t["field"]],
                judged[t["id"]],
            )
    for seed, related in sorted(neighbors(judged.values()).items()):
        field = papers[seed]["field"]
        yield ("related", field, seed, fields[field] - {seed}, related)
    for field, members in fields.items():
        labeled = {i for i in members if labels[i]}
        graph = neighbors(descriptor_groups(labels, labeled))
        for seed, related in sorted(graph.items()):
            yield ("descriptor", field, seed, labeled - {seed}, related)
        for seed in sorted(members):
            yield (
                "field",
                field,
                seed,
                set(range(len(papers))) - {seed},
                members - {seed},
            )


def summarize(rows):
    first = rows[0]
    result = {
        "n": len(rows),
        "candidate_range": [
            min(x["candidates"] for x in rows),
            max(x["candidates"] for x in rows),
        ],
        "mean_relevant": round(statistics.mean(x["relevant"] for x in rows), 3),
        "random_r10": round(
            statistics.mean(min(1, 10 / x["candidates"]) for x in rows), 4
        ),
    }
    for method in first["metrics"]:
        result[method] = {
            metric: round(
                statistics.mean(row["metrics"][method][metric] for row in rows), 4
            )
            for metric in ("hit1", "r10", "ndcg10")
        }
    return result


def evaluate(corpus, embeddings, extended=False):
    papers = load_papers(corpus)
    labels = read_labels(corpus)
    topics = json.loads(TOPICS.read_text(encoding="utf-8"))
    dense, prompts, details = read_vectors(embeddings, papers, topics, extended)
    texts = [p["title"] + " " + p["abstract"] for p in papers]
    cpu = time.process_time_ns()
    start = time.perf_counter_ns()
    index = Index(texts, dense, prompts)
    lexical_ms = ms(start)
    lexical_cpu_ms = round((time.process_time_ns() - cpu) / 1e6, 4)
    report = defaultdict(list)
    timings = defaultdict(lambda: defaultdict(list))
    for task, field, seed, pool, relevant in cases(papers, topics, labels):
        ranks = index.search(seed, pool, timings[task], extended)
        report[task].append(
            {
                "field": field,
                "candidates": len(pool),
                "relevant": len(relevant),
                "metrics": {m: metrics(hits, relevant) for m, hits in ranks.items()},
            }
        )
    return {
        "corpus_count": len(papers),
        "corpus_sha256": digest(json.dumps([list(p) for p in papers])),
        "topic_count": len(topics),
        "vocabulary": len(index.lexical.words),
        "lexical_ms": lexical_ms,
        "lexical_cpu_ms": lexical_cpu_ms,
        "peak_mib": peak(),
        "runs": details,
        "score_ms": {
            task: {
                m: {
                    "wall": stats([x[0] for x in values]),
                    "cpu": stats([x[1] for x in values]),
                }
                for m, values in times.items()
            }
            for task, times in timings.items()
        },
        "tasks": {task: summarize(rows) for task, rows in report.items()},
        "per_field": {
            task: {
                field: summarize([r for r in rows if r["field"] == field])
                for field in sorted({r["field"] for r in rows})
            }
            for task, rows in report.items()
        },
    }


def confirm_repeat(primary, repeat, expected):
    if len(primary) != expected or primary != repeat:
        raise ValueError("Missing or different question embeddings")
    return expected


def repeated(embeddings, path, extended=False):
    if embeddings.samefile(path):
        raise ValueError("Expected two distinct runs")

    def inputs(db):
        return [
            tuple(row)
            for row in db.execute(
                "SELECT * FROM query_embeddings ORDER BY topic,lang,model"
            )
        ]

    count = (
        len(json.loads(TOPICS.read_text(encoding="utf-8"))) * 2 * len(models(extended))
    )
    with closing(read_only(embeddings)) as original, closing(read_only(path)) as other:
        checked = confirm_repeat(inputs(original), inputs(other), count)
        runs = {m: {} for m in models(extended)}
        for row in other.execute(
            "SELECT * FROM embedding_runs WHERE role IN ('short_en','short_ja')"
        ):
            runs[row["model"]][row["role"]] = json.loads(row["metadata"])
        return {"matching_question_vectors": checked, "runs": runs}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("embeddings", type=Path)
    parser.add_argument(
        "--repeat",
        type=Path,
        help="Verify a separate question rerun and print its timings instead",
    )
    parser.add_argument(
        "--extended",
        action="store_true",
        help="Include E5 base and fuse every dense model with BM25",
    )
    args = parser.parse_args()
    result = (
        repeated(args.embeddings, args.repeat, args.extended)
        if args.repeat
        else evaluate(args.corpus, args.embeddings, args.extended)
    )
    print(json.dumps(result, indent=2))
