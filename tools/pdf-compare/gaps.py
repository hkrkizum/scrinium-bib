"""Exploratory spacing estimates using already measured Hayro ink boxes."""

import csv
import json
import sys
from pathlib import Path
from statistics import median

from analyze import text_metrics


def boundaries(text):
    words = text.split()
    offset = 0
    result = set()
    for word in words[:-1]:
        offset += len(word)
        result.add(offset)
    return result


def infer(text, boxes, ratio):
    if "".join(text.split()) != "".join(box[0] for box in boxes):
        raise ValueError("Cannot pair text and boxes")
    if not boxes:
        return text
    height = median(b[4] - b[2] for b in boxes)
    out = []
    index = 0
    for char in text:
        if not char.isspace():
            b = boxes[index]
            if index and not out[-1].isspace():
                a = boxes[index - 1]
                pair = a[0] + b[0]
                if b[1] < a[1] - height and abs(b[2] - a[2]) > height * 0.65:
                    out.append("\n")
                elif pair.isascii() and pair.isalnum() and b[1] - a[3] > height * ratio:
                    out.append(" ")
            index += 1
        out.append(char)
    return "".join(out)


def rows(corpus, results, width):
    for pdf in sorted(corpus.glob("*.pdf")):
        expected = pdf.with_suffix(".txt").read_text(encoding="utf-8")
        queries = json.loads(pdf.with_suffix(".json").read_bytes())["queries"]
        folder = results / str(width) / pdf.stem / "hayro"
        text = (folder / "text.txt").read_text(encoding="utf-8")
        boxes = json.loads((folder / "positions.json").read_bytes())
        for ratio in (0, 0.25, 0.35, 0.45, 0.55):
            candidate = infer(text, boxes, ratio) if ratio else text
            measured = text_metrics(expected, candidate, queries)
            actual = boundaries(candidate)
            target = boundaries(expected)
            comparable = measured["chars_match"]
            yield {
                "width": width,
                "case": pdf.stem,
                "ratio": ratio or "raw",
                "hits": measured["hits"],
                "queries": len(queries),
                "lines": measured["lines"],
                "correct": len(actual & target) if comparable else None,
                "extra": len(actual - target) if comparable else None,
                "missing": len(target - actual) if comparable else None,
            }


if __name__ == "__main__":
    _, corpus, results = sys.argv
    writer = None
    for width in (1200, 2400):
        for row in rows(Path(corpus), Path(results), width):
            if not writer:
                writer = csv.DictWriter(sys.stdout, fieldnames=row, lineterminator="\n")
                writer.writeheader()
            writer.writerow(row)
