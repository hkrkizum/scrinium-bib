"""Check first-page text, selection and search through the packaged PDF worker."""

import argparse
import json
import subprocess
import sys
from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tests"))
from test_distribution import frame, reply, require


def lines(text):
    # Preserve line and word boundaries, ignoring repeated spaces and EOF.
    return [line.split() for line in text.strip().splitlines()]


def check_page(gui, work, pdf, width):
    label = f"{pdf.stem} at {width}"
    data = pdf.read_bytes()
    expected = pdf.with_suffix(".txt").read_text(encoding="utf-8")
    queries = json.loads(pdf.with_suffix(".json").read_bytes())["queries"]
    request = frame(len(data)) + data + frame({"Page": {"index": 0, "width": width}})
    for term in queries:
        request += frame({"Find": {"term": term, "start": 0}})
    result = subprocess.check_output(
        [gui, "--pdf-render-worker"], cwd=work, input=request, timeout=90
    )
    stream = BytesIO(result)
    require(reply(stream).get("Ready", 0) > 0, f"{label} failed to open")
    image = reply(stream).get("Image")
    require(image, f"{label} failed to render")
    w, h = image["width"], image["height"]
    pixels = stream.read(w * h * 4)
    require(len(pixels) == w * h * 4 and min(pixels) < 245, f"{label} missing ink")

    text = image["text"]
    require(lines(text) == lines(expected), f"{label} changed text or line breaks")
    glyphs = image["glyphs"]
    require("".join(c for c, _ in glyphs) == text, f"{label} changed copied text")
    # At high zoom the preview and the selection layer use different scales.
    gw, gh = image.get("glyph_size", (w, h))
    for char, (left, top, right, bottom) in glyphs:
        if not char.isspace():
            require(
                0 <= left < right <= gw and 0 <= top < bottom <= gh,
                f"{label} invalid selection bounds",
            )
    for index in range(len(queries)):
        require(reply(stream) == {"Found": 0}, f"{label} missed query {index + 1}")
    print(
        f"{label} preview={w}x{h} selection={gw}x{gh} "
        f"lines={len(lines(text))} queries={len(queries)}"
    )
    return len(queries)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("gui", type=Path)
    parser.add_argument("corpus", type=Path)
    args = parser.parse_args()
    cases = ["columns", "english", "formula", "japanese", "scan", "vector"]
    public = ["joss", "stat"]
    if any((args.corpus / f"{name}.pdf").exists() for name in public):
        cases.extend(public)
    with TemporaryDirectory() as work:
        for width in (1200, 2400):
            hits = sum(
                check_page(args.gui.resolve(), work, args.corpus / f"{name}.pdf", width)
                for name in cases
            )
            require(hits == (28 if len(cases) == 8 else 19), "Missing fixture queries")
            print(f"Passed {len(cases)} pages and {hits} queries at width {width}")


if __name__ == "__main__":
    main()
