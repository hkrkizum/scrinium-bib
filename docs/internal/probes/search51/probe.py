"""Standalone lexical reference, synthetic text only. Python 3.11+, Linux."""

import argparse
import importlib
import json
import random
import re
import resource
import statistics
import time
import unicodedata
from collections import Counter, defaultdict
from math import log, log2, sqrt
from pathlib import Path

FIXTURE = json.loads(Path(__file__).with_name("cases.json").read_text(encoding="utf-8"))


def tokens(text):
    text = unicodedata.normalize("NFKC", text).casefold()
    words = []
    for word in re.findall(r"[a-z0-9]+|[\u3040-\u30ff\u4e00-\u9fff]+", text):
        if word.isascii() or len(word) == 1:
            words.append(word)
        else:
            words.extend(word[i : i + 2] for i in range(len(word) - 1))
    return words


def corpus(size):
    """Each work has one metadata fragment (0) and two body pages (1, 2)."""
    works = FIXTURE["works"]
    rng = random.Random(51)
    for work in range(1, size + 1):
        if work <= len(works):
            pages = works[work - 1]
        else:
            # Keep a distractor on a single topic, and vary fragment length.
            topic = rng.choice(FIXTURE["noise"])
            pages = [
                f"{topic} {'report ' * rng.randint(1, 5)}code{work}" for _ in range(3)
            ]
        for page, text in enumerate(pages):
            yield work, page, text


def load_cases():
    for group, query, exact, partial in FIXTURE["queries"]:
        yield group, query, {exact[0]: (2, exact[1]), partial[0]: (1, partial[1])}


def top(rows, allowed=None, k=10):
    """Apply scope and group by work before the cut, with stable tie breaking."""
    best = {}
    for score, work, page in rows:
        if score > 0 and (allowed is None or work in allowed):
            best[work] = min(best.get(work, (0, 0)), (-score, page))
    ranked = sorted((score, work, page) for work, (score, page) in best.items())
    return [(w, p) for _, w, p in ranked[:k]]


def evaluate(hits, truth):
    """Work-level recall, nDCG, and recall with the expected page."""
    hits = hits[:10]
    grades = [truth.get(w, (0, None))[0] for w, _ in hits]
    ideal = sorted((v[0] for v in truth.values()), reverse=True)[:10]

    def dcg(scores):
        return sum((2**s - 1) / log2(i + 2) for i, s in enumerate(scores))

    return (
        sum(g > 0 for g in grades) / len(truth),
        dcg(grades) / dcg(ideal),
        sum(truth.get(w, (0, None))[1] == p for w, p in hits) / len(truth),
    )


class Index:
    def __init__(self, rows):
        self.ids = []
        self.postings = defaultdict(list)
        self.lengths = []
        for row, (work, page, text) in enumerate(rows):
            counts = Counter(tokens(text))
            self.ids.append((work, page))
            self.lengths.append(counts.total())
            for word, tf in counts.items():
                self.postings[word].append((row, tf))
        n = len(self.ids)
        avg = sum(self.lengths) / n
        self.bias = [1.2 * (0.25 + 0.75 * length / avg) for length in self.lengths]
        self.idf = {}
        self.bm = {}
        norm = [0.0] * n
        for word, posting in self.postings.items():
            self.bm[word] = log((1 + n) / (len(posting) + 0.5))
            self.idf[word] = 1 + log((1 + n) / (1 + len(posting)))
            for row, tf in posting:
                norm[row] += (tf * self.idf[word]) ** 2
        self.norm = list(map(sqrt, norm))

    def search(self, query, method, allowed=None):
        counts = Counter(t for t in tokens(query) if t in self.idf)
        norm = sqrt(sum((tf * self.idf[t]) ** 2 for t, tf in counts.items()))
        scores = defaultdict(float)
        for word, qtf in counts.items():
            for row, tf in self.postings[word]:
                if method == "bm25":
                    scores[row] += self.bm[word] * tf * 2.2 / (tf + self.bias[row])
                elif method == "tfidf":
                    scores[row] += (
                        qtf * tf * self.idf[word] ** 2 / (norm * self.norm[row])
                    )
                else:
                    raise ValueError(method)
        return top(((score, *self.ids[i]) for i, score in scores.items()), allowed)


class Lsa:
    """Optional deterministic baseline fitted to the candidate texts only."""

    def __init__(self, rows):
        from sklearn.decomposition import TruncatedSVD
        from sklearn.feature_extraction.text import TfidfVectorizer
        from sklearn.preprocessing import normalize

        self.ids = [(w, p) for w, p, _ in rows]
        self.vectorizer = TfidfVectorizer(analyzer=tokens)
        self.projection = TruncatedSVD(n_components=64, random_state=51)
        matrix = self.vectorizer.fit_transform(text for _, _, text in rows)
        self.vectors = normalize(self.projection.fit_transform(matrix))

    def search(self, query, allowed=None):
        import numpy as np

        vector = self.projection.transform(self.vectorizer.transform([query]))[0]
        length = np.linalg.norm(vector)
        if length < 1e-10:
            return []
        scores = self.vectors @ (vector / length)
        rows = ((scores[i], *self.ids[i]) for i in np.flatnonzero(scores > 1e-10))
        return top(rows, allowed)


def means(columns):
    return [round(statistics.mean(xs), 5) for xs in zip(*columns, strict=True)]


def bench(size, method):
    if method == "lsa":
        # Keep import cost out of construction timing, but include it in RSS.
        importlib.import_module("sklearn.decomposition")
        importlib.import_module("sklearn.feature_extraction.text")

    rows = list(corpus(size))
    start = time.perf_counter_ns()
    if method == "lsa":
        index = Lsa(rows)
        search = index.search
    else:
        index = Index(rows)

        def search(query):
            return index.search(query, method)

    build_ms = (time.perf_counter_ns() - start) / 1e6
    cases = list(load_cases())
    scores = defaultdict(list)
    for group, query, truth in cases:
        scores[group].append(evaluate(search(query), truth))
    samples = []
    for _ in range(10):
        for _, query, _ in cases:
            start = time.perf_counter_ns()
            search(query)
            samples.append((time.perf_counter_ns() - start) / 1e6)
    return {
        "method": method,
        "works": size,
        "fragments": len(rows),
        "queries": len(cases),
        "timed_runs": len(samples),
        "build_ms": round(build_ms, 3),
        "median_ms": round(statistics.median(samples), 5),
        "p95_ms": round(sorted(samples)[(len(samples) * 95 + 99) // 100 - 1], 5),
        "peak_mib": round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024, 2),
        "all": means([s for group in scores.values() for s in group]),
        "groups": {k: means(scores[k]) for k in scores},
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("method", choices=["bm25", "tfidf", "lsa"])
    parser.add_argument("size", type=int, choices=[100, 200, 1000, 10000])
    options = parser.parse_args()
    print(json.dumps(bench(options.size, options.method)))
