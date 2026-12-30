"""Compare first-page probe outputs with fixture text, PDFium boxes and Poppler."""

import argparse
import csv
import json
import math
import subprocess
import sys
from collections import Counter
from difflib import SequenceMatcher
from pathlib import Path
from statistics import mean

import numpy as np


def text_metrics(expected, raw, queries):
    text = " ".join(raw.split())
    folded = text.casefold()
    chars = "".join(raw.split())
    return {
        "nonspace_chars": len(chars),
        "chars_match": chars == "".join(expected.split()),
        "text_match": text == " ".join(expected.split()),
        "lines": len(raw.splitlines()),
        "queries": len(queries),
        "hits": sum(" ".join(q.split()).casefold() in folded for q in queries),
    }


def box_metrics(expected, boxes, pdfium):
    def center(box):
        _, left, top, right, bottom = box
        return (left + right) / 2, (top + bottom) / 2

    chars = "".join(item[0] for item in boxes)
    baseline = "".join(item[0] for item in pdfium)
    # Keep repeated symbols in the alignment. A missing box must not offset
    # every following comparison by one character.
    matches = (
        [(0, 0, len(chars))]
        if chars == baseline
        else SequenceMatcher(
            None, chars, baseline, autojunk=False
        ).get_matching_blocks()
    )
    distances = [
        math.dist(center(boxes[i + k]), center(pdfium[j + k]))
        for i, j, size in matches
        for k in range(size)
    ]
    missing = Counter("".join(expected.split())) - Counter(chars)
    return {
        "boxes": len(boxes),
        "missing_boxes": missing.total(),
        "compared_boxes": len(distances),
        "mean_center_px": round(mean(distances), 4) if distances else None,
        "max_center_px": round(max(distances), 4) if distances else None,
    }


def raster_metrics(reference, frames):
    def rgb(data):
        if len(data) != len(reference):
            raise ValueError("Unexpected frame length")
        return np.frombuffer(data, dtype=np.uint8).reshape(-1, 3)

    images = [rgb(data) for data in frames]
    ref = rgb(reference)
    # One mask for all engines includes both missing and extra ink.
    mask = ref.min(axis=1) < 245
    for image in images:
        mask |= image.min(axis=1) < 245
    count = int(mask.sum())
    target = ref[mask].astype(np.int16)
    return count, [
        float(np.abs(image[mask] - target).mean()) if count else None
        for image in images
    ]


def poppler(pdf, width, height):
    frame = subprocess.check_output(
        [
            "pdftoppm",
            "-singlefile",
            "-cropbox",
            "-scale-to-x",
            str(width),
            "-scale-to-y",
            str(height),
            pdf,
        ]
    )
    header = f"P6\n{width} {height}\n255\n".encode("ascii")
    if not frame.startswith(header) or len(frame) != len(header) + width * height * 3:
        raise ValueError(f"Unexpected Poppler frame for {pdf}")
    return frame[len(header) :]


def compare(pdf, outputs, width):
    expected = pdf.with_suffix(".txt").read_text(encoding="utf-8")
    queries = json.loads(pdf.with_suffix(".json").read_bytes())["queries"]
    engines = ("pdfium", "hayro")
    dirs = [outputs / str(width) / pdf.stem / engine for engine in engines]
    frames = [(path / "page.rgb").read_bytes() for path in dirs]
    boxes = [json.loads((path / "positions.json").read_bytes()) for path in dirs]
    height = len(frames[0]) // (width * 3)
    pixels, errors = raster_metrics(poppler(pdf, width, height), frames)
    for engine, path, positions, error in zip(
        engines, dirs, boxes, errors, strict=True
    ):
        text = (path / "text.txt").read_text(encoding="utf-8")
        yield {
            "width": width,
            "case": pdf.stem,
            "engine": engine,
            **text_metrics(expected, text, queries),
            **box_metrics(expected, positions, boxes[0]),
            "foreground_pixels": pixels,
            "mae": round(error, 4) if error is not None else None,
        }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("outputs", type=Path)
    parser.add_argument("width", type=int)
    args = parser.parse_args()
    rows = [
        row
        for pdf in sorted(args.corpus.glob("*.pdf"))
        for row in compare(pdf, args.outputs, args.width)
    ]
    if not rows:
        parser.error("No PDF fixtures found")
    writer = csv.DictWriter(sys.stdout, fieldnames=rows[0].keys(), lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)


if __name__ == "__main__":
    main()
