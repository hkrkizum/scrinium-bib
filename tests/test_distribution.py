"""Smoke test a bundle with python3 tests/test_distribution.py PACKAGE_ROOT."""

import argparse
import json
import os
import struct
import subprocess
from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory


def one_page_pdf():
    # A red square in the upper left and one searchable line of text.
    content = b"1 0 0 rg 0 72 8 8 re f 0 g BT /F 14 Tf 12 32 Td (Scrinium) Tj ET"
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        (
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 80] /Contents 4 0 R "
            b"/Resources << /Font << /F 5 0 R >> >> >>"
        ),
        b"<< /Length %d >>\nstream\n%s\nendstream" % (len(content), content),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    pdf = bytearray(b"%PDF-1.7\n")
    offsets = []
    for number, obj in enumerate(objects, 1):
        offsets.append(len(pdf))
        pdf += b"%d 0 obj\n%s\nendobj\n" % (number, obj)
    xref = len(pdf)
    count = len(objects) + 1
    pdf += b"xref\n0 %d\n0000000000 65535 f \n" % count
    for offset in offsets:
        pdf += b"%010d 00000 n \n" % offset
    pdf += b"trailer\n<< /Size %d /Root 1 0 R >>\n" % count
    pdf += b"startxref\n%d\n%%%%EOF\n" % xref
    return pdf


def frame(value):
    data = json.dumps(value).encode("ascii")
    return struct.pack("<I", len(data)) + data


def reply(stream):
    (size,) = struct.unpack("<I", stream.read(4))
    return json.loads(stream.read(size))


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def check_bundle(root, work):
    suffix = ".exe" if os.name == "nt" else ""
    cli = root / ("reference-cli" + suffix)
    gui = root / ("scrinium-bib" + suffix)
    for binary in (cli, gui):
        require(binary.is_file(), f"Missing {binary.name} in package root")
    usage = subprocess.run(
        [cli], check=False, cwd=work, input=b"", capture_output=True, timeout=10
    )
    require(
        usage.returncode == 1 and b"usage: reference-cli benchmark" in usage.stderr,
        "CLI did not report the expected usage",
    )

    pdf = one_page_pdf()
    request = frame(len(pdf)) + pdf + frame({"Page": {"index": 0, "width": 120}})
    # The next frame must start immediately after the raw BGRA raster.
    request += frame({"Find": {"term": "scrinium", "start": 0}})
    result = subprocess.run(
        [gui, "--pdf-render-worker"],
        check=False,
        cwd=work,
        input=request,
        capture_output=True,
        timeout=20,
    )
    require(result.returncode == 0, "PDF worker did not exit successfully")
    stream = BytesIO(result.stdout)
    require(reply(stream) == {"Ready": 1}, "Worker could not open one page with PDFium")
    image = reply(stream).get("Image", {})
    size = (image.get("width"), image.get("height"))
    require(size == (120, 80), "Wrong image dimensions")
    require(image.get("text") == "Scrinium", "Incorrect page text")
    glyphs = "".join(ch for ch, _ in image.get("glyphs", []))
    require(glyphs == "Scrinium", "Incorrect glyphs")
    pixels = stream.read(120 * 80 * 4)
    require(len(pixels) == 120 * 80 * 4, "Truncated raster")
    require(
        pixels[:4] == b"\x00\x00\xff\xff" and pixels[-4:] == b"\xff" * 4,
        "Incorrect raster colors",
    )
    require(reply(stream) == {"Found": 0}, "Page search or raster framing failed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package_root", type=Path)
    root = parser.parse_args().package_root.resolve()
    with TemporaryDirectory() as work:
        check_bundle(root, work)
    print("CLI usage and PDF worker checks passed")
