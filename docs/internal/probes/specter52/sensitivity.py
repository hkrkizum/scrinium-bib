"""Hold scores fixed and omit one provisional topic at a time."""

import argparse
import json
from collections import defaultdict
from pathlib import Path
from statistics import mean

from compare import (
    Index,
    cases,
    judgments,
    load_papers,
    metrics,
    read_labels,
    read_vectors,
)
from encode import TOPICS


def contrast(rows, first, second):
    delta = [(group, scores[first] - scores[second]) for group, scores in rows]
    topics = sorted(set().union(*(g for g, _ in delta)))
    omitted = {}
    for topic in topics:
        kept = [d for g, d in delta if topic not in g]
        if not kept:
            raise ValueError("No queries remain")
        omitted[topic] = round(mean(kept), 6)
    wins = sum(d > 0 for _, d in delta)
    losses = sum(d < 0 for _, d in delta)
    return {
        "wins_ties_losses": [wins, len(delta) - wins - losses, losses],
        "mean_difference": round(mean(d for _, d in delta), 6),
        "without_topic": omitted,
    }


def pairs(extended):
    if extended:
        return [
            ("e5-fp32", "e5-int8"),
            ("rrf-e5-fp32", "e5-fp32"),
            ("rrf-e5-fp32", "rrf-e5-int8"),
            ("e5-base-fp32", "e5-fp32"),
            ("e5-base-int8", "e5-int8"),
            ("e5-base-fp32", "e5-base-int8"),
            ("rrf-e5-base-fp32", "e5-base-fp32"),
            ("rrf-e5-base-int8", "e5-base-int8"),
            ("rrf-e5-base-fp32", "rrf-e5-fp32"),
            ("rrf-e5-base-int8", "rrf-e5-int8"),
        ]
    return [
        ("specter2", "e5-fp32"),
        ("e5-fp32", "e5-int8"),
        ("rrf-specter2", "specter2"),
        ("rrf-e5-int8", "e5-int8"),
    ]


def evaluate(db, extended=False):
    papers = load_papers(db)
    topics = json.loads(TOPICS.read_text(encoding="utf-8"))
    groups = judgments(papers, topics)
    vectors, prompts, _ = read_vectors(db, papers, topics, extended)
    index = Index([p["title"] + " " + p["abstract"] for p in papers], vectors, prompts)
    collected = defaultdict(list)
    for task, _, seed, pool, relevant in cases(papers, topics, read_labels(db)):
        if task not in ("related", "short_en", "short_ja"):
            continue
        tags = (
            {k for k, values in groups.items() if seed in values}
            if task == "related"
            else {seed[0]}
        )
        ranks = index.search(seed, pool, defaultdict(list), extended)
        scores = {m: metrics(r, relevant)["r10"] for m, r in ranks.items()}
        collected[task].append((tags, scores))
    baseline = json.loads(
        Path(__file__)
        .with_name("e5-results.json" if extended else "results.json")
        .read_text(encoding="utf-8")
    )
    result = {}
    for task, rows in collected.items():
        for method in rows[0][1]:
            measured = mean(x[method] for _, x in rows)
            if round(measured, 4) != baseline["tasks"][task][method]["r10"]:
                raise ValueError("Ranking drift: " + task + " " + method)
        result[task] = {
            a + " minus " + b: contrast(rows, a, b) for a, b in pairs(extended)
        }
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("evaluation", type=Path)
    parser.add_argument("--extended", action="store_true")
    args = parser.parse_args()
    print(json.dumps(evaluate(args.evaluation, args.extended), indent=2))
