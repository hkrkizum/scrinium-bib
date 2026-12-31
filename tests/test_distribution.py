"""Smoke test a bundle with python3 tests/test_distribution.py PACKAGE_ROOT."""

import argparse
import json
import mmap
import os
import struct
import subprocess
import sys
from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
from xml.etree import ElementTree


def one_page_pdf():
    # A red square in the upper left and positioned words and a line break.
    content = b"1 0 0 rg 0 72 8 8 re f 0 g BT /F 12 Tf 12 32 Td [(Scrinium) -320 (PDF)] TJ 0 -16 Td (viewer) Tj ET"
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
    return assemble_pdf(objects)


def assemble_pdf(objects):
    """Write a small deterministic object graph and its classic PDF xref."""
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


def check_attribution(root):
    notice = root / "NOTICE.txt"
    require(notice.is_file(), "Missing citation style notice")
    text = notice.read_text(encoding="utf-8")
    for item in (
        "https://citationstyles.org/",
        "https://github.com/citation-style-language/styles",
        "https://github.com/citation-style-language/locales",
        "https://creativecommons.org/licenses/by-sa/3.0/",
        "CC BY-SA 3.0",
        "hayagriva-0.10.1 - MIT",
        "citationberg-0.7.0 - MIT",
        "clipboard-win 5.5.0",
        "error-code 3.4.0",
        "Boost Software License - Version 1.0",
    ):
        require(item in text, f"Missing citation style attribution: {item}")

    # Only the build checks need source XML. The app embeds the offline catalog.
    assets = Path(__file__).resolve().parents[1] / "crates/reference-citation/assets"
    styles = list(assets.glob("*.csl"))
    locales = list(assets.glob("locales-*.xml"))
    require(len(styles) == 7 and len(locales) == 3, "Unexpected citation assets")
    for source in styles + locales:
        xml = ElementTree.parse(source)
        credits = [source.name]
        for role in ("author", "contributor", "translator"):
            for name in xml.iterfind(f"./{{*}}info/{{*}}{role}/{{*}}name"):
                credits.append(f"  {role}: {name.text}")
        require(
            "\n".join(credits) in text.split("\n\n"),
            f"Incomplete credits for {source.name}",
        )


def check_citation_styles(gui, work):
    result = subprocess.run(
        [gui, "--check-citation-styles"],
        check=False,
        cwd=work,
        input=b"",
        capture_output=True,
        timeout=20,
    )
    require(result.returncode == 0, "Offline citation style checks failed")
    # The Windows GUI subsystem does not guarantee a console.
    if os.name != "nt":
        require(
            result.stdout.strip() == b"Citation style checks passed: 6",
            "Did not check all six citation styles",
        )


def check_notices(gui, work):
    source = Path(__file__).resolve().parents[1]
    sys.path.insert(0, str(source / "crates/scrinium-bib"))
    import notices

    check_attribution(source / "crates/reference-citation/assets")
    raw = subprocess.check_output(
        [gui, "--licenses-json"], input=b"", cwd=work, timeout=20
    )
    entries = json.loads(raw)
    catalog = {row["title"]: row["text"] for row in entries}
    require(len(catalog) == len(entries), "Duplicate license names")
    require(all(text.strip() for text in catalog.values()), "Empty license text")
    for title, original in notices.bundled():
        require(catalog.get(title) == original, f"Missing or changed notice: {title}")
    for crate in ["gpui", "hayro", "libsqlite3-sys"]:
        require(any(key.startswith(crate + " ") for key in catalog), f"Missing {crate}")
    require(
        any(key.startswith("clipboard-win ") for key in catalog) == (os.name == "nt"),
        "Catalog target mismatch",
    )
    require(not any(k.startswith("pdfium-render ") for k in catalog), "Old PDF runtime")
    mpl = catalog.get("option-ext 0.2.0 - MPL-2.0", "")
    for item in [
        "Mozilla Public License",
        "https://crates.io/api/v1/crates/option-ext/0.2.0/download",
        "pub trait OptionExt<T>",
        "impl<T> OptionExt<T> for Option<T>",
    ]:
        require(item in mpl, f"Missing MPL notice or source: {item}")
    for prefix, attribution in [
        ("hayro ", "Copyright (c) The Hayro Authors"),
        ("hayro-font ", "Foxit Software Inc."),
        ("hayro-font ", "Copyright 2014 PDFium Authors."),
        ("hayro-cmap ", "Copyright 1990-2023 Adobe."),
        ("hayro-interpret ", "CC0 1.0 Universal"),
        ("hayro-jpeg2000 ", "CC0 1.0 Universal"),
        ("hayro-syntax ", "Copyright 2018 the Kurbo Authors"),
        ("alloc-stdlib ", "Copyright (c) 2016 Dropbox, Inc."),
    ]:
        require(
            any(
                key.startswith(prefix) and attribution in text
                for key, text in catalog.items()
            ),
            f"Missing PDF credit: {attribution}",
        )


def check_bundle(root, work):
    suffix = ".exe" if os.name == "nt" else ""
    gui = root / ("scrinium-bib" + suffix)
    require(gui.is_file(), f"Missing {gui.name} in package root")
    require(list(root.iterdir()) == [gui], "Expected one executable and no sidecars")
    # Ship the DOCX workflow without developer commands or add-in registration.
    with (
        gui.open("rb") as file,
        mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as data,
    ):
        require(data.find(b"word-standard\t") >= 0, "Missing Word standard DOCX menu")
        require(data.find(b"project-word-start\t") >= 0, "Missing Word project menu")
        require(data.find(b"preview-body\t") >= 0, "Missing live Word preview")
        require(data.find(b"preview-pages\t") >= 0, "Missing WordCraft rendering")
        require(data.find(b"draft-standard\t") >= 0, "Missing draft export option")
        for marker in (
            b"ScriniumEditButton",
            b"--word-docx-check",
            b"--word-pick",
            b"word-setup-title\t",
            b"scrinium_word.dll",
            b"SCRINIUM_WRITER_LIBRARY",
        ):
            require(
                data.find(marker) < 0, "Unexpected retired Office command in package"
            )
    check_notices(gui, work)
    check_citation_styles(gui, work)
    check_pdf_worker(gui, work)
    check_docx_worker(gui, work)
    from test_odt_drafts import check_odt_worker

    check_odt_worker(gui)


def check_docx_worker(gui, work):
    # Both modes must work from the single executable on a clean host.
    from test_word_drafts import write_draft

    path = work / "sample.docx"
    write_draft(path)
    data = path.read_bytes()
    path.unlink()

    def run(mode, source):
        return subprocess.run(
            [gui, "--docx-page-worker", mode],
            check=False,
            input=source,
            cwd=work,
            capture_output=True,
            timeout=45,
        )

    page = run("0", data)
    require(page.returncode == 0, "WordCraft did not return a page")
    count, width, height, points = struct.unpack("<IIIf", page.stdout[:16])
    require(500 < points < 700, "Missing page width in points")
    require(count == 1 and width > 0 and height > 0, "Wrong DOCX geometry")
    require(len(page.stdout) == 16 + width * height * 4, "Truncated DOCX page")
    require(min(page.stdout[16:]) < 160, "Blank DOCX proof")
    pdf = run("pdf", data)
    require(pdf.returncode == 0 and pdf.stdout.startswith(b"%PDF-"), "Missing PDF")
    # Request different pages from one layout and verify framing after each
    # raster. The last index should clamp to the end of a shortened document.
    write_draft(
        path,
        extra="<w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>Last page</w:t></w:r></w:p>",
    )
    source = path.read_bytes()
    path.unlink()
    commands = struct.pack("<I", len(source)) + source + struct.pack("<III", 0, 1, 1000)
    result = run("stream", commands)
    require(result.returncode == 0, "WordCraft did not accept a persistent session")
    stream = BytesIO(result.stdout)
    (length,) = struct.unpack("<I", stream.read(4))
    require(0 < length <= 32 * 1024 * 1024, "Unbounded page map")
    atlas = BytesIO(stream.read(length))
    pages, paragraphs = struct.unpack("<II", atlas.read(8))
    require(pages == 2, "Missing page layout")
    lines = []
    for _ in range(paragraphs):
        (length,) = struct.unpack("<I", atlas.read(4))
        lines.append(atlas.read(length).decode("utf-8"))
    require("Last page" in lines, "Missing page text")
    widths = []
    for _ in range(pages):
        width, height, runs = struct.unpack("<ffI", atlas.read(12))
        require(width > 0 and height > 0 and runs > 0, "Empty page map")
        widths.append(width)
        require(len(atlas.read(28 * runs)) == 28 * runs, "Short page map")
    require(not atlas.read(), "Surplus map data")
    pixels = []
    for index in (0, 1, 1):
        count, w, h, pt = struct.unpack("<IIIf", stream.read(16))
        require(count == 2 and 0 < max(w, h) <= 3072, "Bad streamed page size")
        require(abs(pt - widths[index]) < 0.01, "Stale page map")
        raster = stream.read(w * h * 4)
        require(len(raster) == w * h * 4 and min(raster) < 160, "Blank page")
        pixels.append(raster)
    require(pixels[0] != pixels[1] == pixels[2], "Wrong page after navigation")
    require(not stream.read(), "Surplus bytes after the last page")
    oversized = run("stream", struct.pack("<I", 2**32 - 1))
    require(
        oversized.returncode != 0 and not oversized.stdout, "Allowed oversized DOCX"
    )
    bad = run("0", b"invalid input")
    require(bad.returncode != 0 and not bad.stdout, "Accepted invalid DOCX")


def check_pdf_worker(gui, work):
    pdf = one_page_pdf()
    request = frame(len(pdf)) + pdf + frame({"Page": {"index": 0, "width": 120}})
    # Indexing must reproduce the selectable text, including soft line breaks.
    request += frame({"Extract": {"index": 0}})
    # The page at this zoom exceeds the preview budget. Render its lower
    # left tile, where text is visible but the upper red square is not.
    tile = {"page_width": 3000, "page_height": 2000, "x": 0, "y": 1000}
    request += frame({"Tile": {"index": 0, "tile": tile}})
    # The next frame must start immediately after the raw BGRA raster.
    request += frame({"Find": {"term": "scrinium PDF viewer", "start": 0}})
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
    require(reply(stream) == {"Ready": 1}, "Worker could not open one page with Hayro")
    image = reply(stream).get("Image", {})
    size = (image.get("width"), image.get("height"))
    require(size == (120, 80), "Wrong image dimensions")
    require(image.get("text") == "Scrinium PDF\nviewer", "Incorrect page text")
    glyphs = "".join(ch for ch, _ in image.get("glyphs", []))
    require(glyphs == "Scrinium PDF\nviewer", "Incorrect glyphs")
    pixels = stream.read(120 * 80 * 4)
    require(len(pixels) == 120 * 80 * 4, "Truncated raster")
    require(
        pixels[:4] == b"\x00\x00\xff\xff" and pixels[-4:] == b"\xff" * 4,
        "Incorrect raster colors",
    )
    require(
        reply(stream) == {"Text": {"index": 0, "text": glyphs}},
        "Indexed PDF text does not align with viewer glyphs",
    )
    # The next frame must follow immediately, without a second page raster.
    require(reply(stream) == {"Tile": tile}, "Wrong PDF zoom tile")
    pixels = stream.read(1000 * 1000 * 4)
    require(len(pixels) == 1000 * 1000 * 4, "Truncated PDF zoom tile")
    require(
        pixels[:4] == b"\xff" * 4 and b"\x00\x00\x00\xff" in pixels,
        "Expected a clipped white margin and black text on the PDF zoom tile",
    )
    require(reply(stream) == {"Found": 0}, "Page search or raster framing failed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package_root", type=Path)
    parser.add_argument("--attribution-only", action="store_true")
    args = parser.parse_args()
    root = args.package_root.resolve()
    if args.attribution_only:
        check_attribution(root)
        print("Citation attribution checks passed")
    else:
        with TemporaryDirectory() as work:
            check_bundle(root, Path(work))
        print("Citation styles, attribution, PDF, DOCX and ODT worker checks passed")
