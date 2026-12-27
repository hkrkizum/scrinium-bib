"""Synthetic first-page probes for ReportLab 4.4.9 and Pillow 13.0.0.

Run fixtures.py OUTPUT_DIR with SCRINIUM_JA_FONT pointing at the regular
BIZ UDPGothic 1.051 TTF from flake.nix. SCRINIUM_LATIN_FONT can override
the system DejaVu Serif (2.37) path. No external PDF or font is fetched.
"""

import argparse
import json
import math
import os
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont
from reportlab.lib.utils import ImageReader
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.ttfonts import TTFont
from reportlab.pdfgen.canvas import Canvas

SERIF = os.environ.get(
    "SCRINIUM_LATIN_FONT", "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf"
)


class Page:
    def __init__(self, path):
        self.path = path
        self.pdf = Canvas(
            str(path),
            pagesize=(600, 800),
            invariant=1,
            pageCompression=1,
            initialFontName="serif",
        )
        self.lines = []

    def line(self, x, y, text, size=11, font="serif"):
        if x + pdfmetrics.stringWidth(text, font, size) > 570 or y < 20:
            raise ValueError(f"Text outside margins in {self.path.stem}")
        self.pdf.setFont(font, size)
        self.pdf.drawString(x, y, text)
        self.lines.append(text)

    def finish(self, *terms):
        self.pdf.save()
        # Build the oracle from source strings, independently of both readers.
        expected = "".join(line + "\n" for line in self.lines)
        if any(expected.count(term) != 1 for term in terms):
            raise ValueError(f"Ambiguous query in {self.path.stem}")
        self.path.with_suffix(".txt").write_text(expected, encoding="utf-8")
        self.path.with_suffix(".json").write_text(
            json.dumps({"queries": terms}) + "\n", encoding="ascii"
        )


def english(page):
    for number in range(1, 13):
        page.line(46, 736, "Seasonal patterns in a model watershed", 22)
        for row in range(36):
            site = (number - 1) * 36 + row + 1
            page.line(
                46,
                695 - row * 17,
                f"Station {site:03}: streamflow increased by {site % 7 + 2} percent after rainfall.",
            )
        page.line(46, 50, f"Simulated observations     Page {number} of 12")
        if number == 1:
            first = page.lines
        page.lines = []
        page.pdf.showPage()
    page.lines = first
    page.finish("watershed", "Station 018", "Page 1 of 12")


def japanese(page):
    page.line(
        46,
        736,
        "\u5b63\u7bc0\u5909\u5316\u3068\u6e56\u6cbc\u306e\u900f\u660e\u5ea6",
        22,
        "jp",
    )
    page.line(
        46,
        691,
        "\u8981\u65e8\u3000\u964d\u96e8\u5f8c\u306e\u6c34\u8cea\u5909\u5316\u3092\u8abf\u3079\u308b\u305f\u3081\uff0c\u89b3\u6e2c\u5730\u70b9\u3054\u3068\u306e\u5024\u3092\u6bd4\u8f03\u3057\u305f\u3002",
        13,
        "jp",
    )
    for row in range(24):
        page.line(
            46,
            642 - row * 23,
            f"\u5730\u70b9{row + 1:02}\u3000\u6c34\u6df1\u306f{row + 3}\u30e1\u30fc\u30c8\u30eb\u3067\uff0c\u5348\u524d\u4e2d\u306b\u6c34\u6e29\u3092\u6e2c\u5b9a\u3057\u305f\u3002",
            12,
            "jp",
        )
    page.line(
        46,
        50,
        "\u56f3\u8868\u306e\u6570\u5024\u306f\u3059\u3079\u3066\u67b6\u7a7a\u306e\u3082\u306e\u3067\u3059\u3002",
        11,
        "jp",
    )
    page.finish(
        "\u6e56\u6cbc\u306e\u900f\u660e\u5ea6",
        "\u964d\u96e8\u5f8c",
        "\u5730\u70b918",
        "\u67b6\u7a7a",
    )


def formula(page):
    page.line(46, 736, "A discrete diffusion model", 22)
    page.line(
        46,
        681,
        "Regression coefficients: \u03b1 = 0.45, \u03b2 = 0.22, \u03b3 = 0.08",
        15,
    )
    page.line(
        46,
        635,
        "Flux: \u0394Q = \u03bb \u222b f(t) dt   \u2219   0 \u2264 t \u2264 \u03c0",
        15,
    )
    # Move baselines explicitly so position extraction has work to do.
    for row in range(18):
        cursor = page.pdf.beginText(46, 580 - row * 27)
        label = f"Step {row + 1:02}     C"
        parts = [
            (label, 14, 0),
            ("n", 9, -4),
            (" = x", 14, 0),
            ("2", 9, 6),
            (" + \u03b4", 14, 0),
        ]
        for text, size, rise in parts:
            cursor.setFont("serif", size)
            cursor.setRise(rise)
            cursor.textOut(text)
        cursor.setRise(0)
        page.pdf.drawText(cursor)
        page.lines.append("".join(text for text, _, _ in parts))
    page.finish("diffusion", "\u03b1", "\u0394Q", "\u03c0", "Step 15")


def columns(page):
    page.line(40, 736, "Two independent observation periods", 22)
    for x, heading, name in [(40, "Methods", "North"), (316, "Results", "South")]:
        page.line(x, 694, heading, 16)
        for row in range(40):
            page.line(
                x,
                662 - row * 15,
                f"{name} {row + 1:02}   Counts at the forest boundary.",
                10,
            )
    page.finish("Methods", "North 28", "Results", "South 34")


def vector(page):
    page.line(46, 736, "Oscillations in synthetic time series", 22)
    for plot in range(3):
        y = 580 - plot * 215
        page.line(46, y + 108, f"Figure {plot + 1}. Simulated amplitude")
        page.pdf.setStrokeColorRGB(0.75, 0.78, 0.82)
        for tick in range(-4, 5):
            page.pdf.line(48, y + tick * 20, 552, y + tick * 20)
        for curve in range(6):
            path = page.pdf.beginPath()
            path.moveTo(48, y)
            for i in range(1, 1009):
                x = i / 1008
                path.lineTo(
                    48 + 504 * x,
                    y + 80 * math.sin(x * 25 * (plot + 1)) * math.exp(-curve * x),
                )
            page.pdf.setStrokeColorRGB(curve / 6, 0.22, 0.82 - curve / 8)
            page.pdf.drawPath(path)
    page.finish("Oscillations", "Figure 2", "Figure 3")


def scan(page):
    image = Image.new("RGB", (1800, 2400), "#faf9f3")
    draw = ImageDraw.Draw(image)
    font = ImageFont.truetype(SERIF, 36)
    for row in range(45):
        draw.text(
            (86, 82 + row * 50),
            f"Record {row + 1:02}   A raster facsimile without a text layer.",
            font=font,
            fill="#172536",
        )
    page.pdf.drawImage(ImageReader(image), 0, 0, 600, 800)
    page.finish()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    dest = parser.parse_args().directory
    dest.mkdir(parents=True, exist_ok=True)
    pdfmetrics.registerFont(TTFont("serif", SERIF))
    pdfmetrics.registerFont(TTFont("jp", os.environ["SCRINIUM_JA_FONT"]))
    for case in (english, japanese, formula, columns, vector, scan):
        case(Page(dest / f"{case.__name__}.pdf"))


if __name__ == "__main__":
    main()
