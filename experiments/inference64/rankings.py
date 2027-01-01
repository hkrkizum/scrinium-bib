"""Compare corresponding vectors and field-restricted rankings in saved runs."""

import argparse
import json
from pathlib import Path

import numpy as np
from bench import agreement, parity, ref, validate


def main(args):
    papers = ref.load_papers(args.db)
    topics = json.loads(ref.TOPICS.read_text())
    if (len(papers), len(topics)) != (150, 18):
        raise ValueError("unexpected workload")

    def ranks(x):
        scores = x[150:] @ x[:150].T
        return [
            ref.rank(
                row, [i for i, p in enumerate(papers) if p["field"] == topic["field"]]
            )
            for topic, row in zip(topics * 2, scores, strict=True)
        ]

    base = validate(np.load(args.control, allow_pickle=False), 186)
    gold = ranks(base)
    for path in args.runs:
        data = validate(np.load(path, allow_pickle=False), 186)
        order = ranks(data)
        print(
            json.dumps(
                {
                    "engine": path.stem,
                    "control": args.control.stem,
                    **parity(data, base),
                    "en": agreement(gold[:18], order[:18]),
                    "ja": agreement(gold[18:], order[18:]),
                }
            )
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("db", type=Path)
    parser.add_argument("control", type=Path)
    parser.add_argument("runs", type=Path, nargs="+")
    main(parser.parse_args())
