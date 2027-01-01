"""Isolate the effects of using complete PDF text, and of ranking by best page."""

import argparse
import json
import math
import re
import statistics
import time
from collections import Counter, defaultdict
from contextlib import closing
from pathlib import Path

from compare import cases, metrics, tokens
from encode import TOPICS, load_papers, ms, peak, read_only, stats

ANCHORS = Path(__file__).with_name("anchors.json")


class Index:
    def __init__(self, texts):
        postings = defaultdict(list)
        lengths = []
        for i, text in enumerate(texts):
            counts = Counter(tokens(text))
            lengths.append(counts.total())
            for word, freq in counts.items():
                postings[word].append((i, freq))
        average = statistics.mean(lengths)
        bias = [1.2 * (0.25 + 0.75 * n / average) for n in lengths]
        for word, rows in postings.items():
            idf = math.log((1 + len(lengths)) / (len(rows) + 0.5))
            postings[word] = [
                (i, idf * freq * 2.2 / (freq + bias[i])) for i, freq in rows
            ]
        self.postings = postings

    def scores(self, text):
        scores = Counter()
        for word in dict.fromkeys(tokens(text)):
            for row, value in self.postings.get(word, ()):
                scores[row] += value
        return scores


def check_pages(counts, pages):
    expected = [(key, n) for key in sorted(counts) for n in range(1, counts[key] + 1)]
    if list(pages) != expected:
        raise ValueError("Missing, extra or duplicate pages")


def read_pages(path):
    with closing(read_only(path)) as db:
        counts = dict(db.execute("SELECT id,page_count FROM papers"))
        rows = list(
            db.execute("SELECT paper_id,page,text FROM pages ORDER BY paper_id,page")
        )
    check_pages(counts, ((i, p) for i, p, _ in rows))
    return rows


def group(scores, pages, pool, limit=10):
    best = {}
    for i, score in scores.items():
        paper, page = pages[i]
        if paper in pool:
            best[paper] = min(best.get(paper, (0, 0)), (-score, page))
    keys = sorted(best, key=lambda p: (best[p][0], p))
    return [(k, best[k][1]) for k in keys[:limit]]


def anchor_metrics(hits, relevant):
    result = metrics([h[0] for h in hits], relevant)
    result["located10"] = sum(
        page in relevant.get(paper, ()) for paper, page in hits[:10]
    ) / len(relevant)
    return result


def check_anchors(anchors, pages, texts):
    def normalize(text):
        return " " + " ".join(re.findall(r"[a-z0-9]+", text.casefold())) + " "

    bodies = [normalize(txt) for _, _, txt in pages]
    abstracts = [normalize(text) for text in texts]
    for phrase, relevant in anchors.items():
        key = normalize(phrase)
        actual = {
            (i, p) for (i, p, _), text in zip(pages, bodies, strict=True) if key in text
        }
        expected = {(i, p) for i, numbers in relevant.items() for p in numbers}
        if actual != expected or any(key in text for text in abstracts):
            raise ValueError(f"Stale literal judgment: {phrase}")


def benchmark(path, unit):
    cpu = time.process_time_ns()
    start = time.perf_counter_ns()
    papers = load_papers(path)
    lookup = {p["id"]: i for i, p in enumerate(papers)}
    pmc = {p["pmcid"]: i for i, p in enumerate(papers)}
    texts = [p["title"] + " " + p["abstract"] for p in papers]
    pages = (
        []
        if unit == "abstract"
        else [(lookup[i], p, txt) for i, p, txt in read_pages(path)]
    )
    read_ms = ms(start)
    read_cpu_ms = round((time.process_time_ns() - cpu) / 1e6, 4)
    cpu = time.process_time_ns()
    start = time.perf_counter_ns()
    units = [(i, 0) for i in range(len(papers))]
    if unit == "abstract":
        index = Index(texts)
    elif unit == "document":
        parts = defaultdict(list)
        for i, _, text in pages:
            parts[i].append(text)
        index = Index("\n".join(parts[i]) for i, _ in units)
    else:
        units = [(i, p) for i, p, _ in pages]
        index = Index(text for _, _, text in pages)
    result = {
        "unit": unit,
        "rows": len(units),
        "terms": len(index.postings),
        "read_ms": read_ms,
        "read_cpu_ms": read_cpu_ms,
        "build_ms": ms(start),
        "build_cpu_ms": round((time.process_time_ns() - cpu) / 1e6, 4),
        "index_peak_mib": peak(),
    }
    topics = json.loads(TOPICS.read_text(encoding="utf-8"))
    anchors = {
        s: {pmc[k]: v for k, v in labels.items()}
        for s, labels in json.loads(ANCHORS.read_text()).items()
    }
    timings = defaultdict(list)
    durations = defaultdict(list)
    scores = defaultdict(list)

    def search(task, text, pool):
        cpu = time.process_time_ns()
        start = time.perf_counter_ns()
        hits = group(index.scores(text), units, pool)
        timings[task].append(ms(start))
        durations[task].append((time.process_time_ns() - cpu) / 1e6)
        return hits

    for task, _, seed, pool, related in cases(papers, topics, [set() for _ in papers]):
        if task not in ("short_en", "short_ja", "related"):
            continue
        text = texts[seed] if isinstance(seed, int) else seed[2]
        hits = search(task, text, pool)
        scores[task].append(metrics([i for i, _ in hits], related))
    for phrase, matching in anchors.items():
        hits = search("literal", phrase, set(range(len(papers))))
        record = anchor_metrics(hits, matching)
        if unit != "page":
            del record["located10"]
        scores["literal"].append(record)
    result["search_peak_mib"] = peak()
    if pages:
        check_anchors(anchors, pages, texts)
    result["tasks"] = {
        task: {
            "n": len(items),
            "wall_ms": stats(timings[task]),
            "cpu_ms": stats(durations[task]),
            **{
                key: round(statistics.mean(x[key] for x in items), 4)
                for key in items[0]
            },
        }
        for task, items in scores.items()
    }
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("unit", choices=("abstract", "document", "page"))
    args = parser.parse_args()
    print(json.dumps(benchmark(args.corpus, args.unit), indent=2))
