"""ODT fixtures for the standalone app. No Writer installation is needed."""

import struct
import subprocess
from io import BytesIO
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile

ODF = "urn:oasis:names:tc:opendocument:xmlns:"
MIME = "application/vnd.oasis.opendocument.text"


def odt(last="Alpha", styles=None, *, extra=""):
    body = f"""<office:document-content xmlns:office="{ODF}office:1.0"
      xmlns:text="{ODF}text:1.0" xmlns:style="{ODF}style:1.0"
      xmlns:fo="{ODF}xsl-fo-compatible:1.0" office:version="1.3">
      <office:automatic-styles><style:style style:family="text" style:name="T1">
      <style:text-properties fo:font-style="italic"/></style:style>
      <style:style style:name="Next" style:family="paragraph">
      <style:paragraph-properties fo:break-before="page"/></style:style></office:automatic-styles>
      <office:body><office:text>
      <text:p>&#21407;&#31295; &amp; form [@somthing-comment]</text:p>
      <text:p>First [[cite:Al<text:span text:style-name="T1">pha]]</text:span> end</text:p>
      <text:p>Second [[cite:Beta]]</text:p>
      <text:p>Repeat [[cite:{last}]]</text:p>{extra}
      </office:text></office:body></office:document-content>"""
    manifest = f"""<manifest:manifest xmlns:manifest="{ODF}manifest:1.0" manifest:version="1.3">
      <manifest:file-entry manifest:full-path="/" manifest:media-type="{MIME}"/>
      <manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>
      </manifest:manifest>"""
    if styles is not None:
        manifest = manifest.replace(
            "</manifest:manifest>",
            '<manifest:file-entry manifest:full-path="styles.xml" '
            'manifest:media-type="text/xml"/></manifest:manifest>',
        )
    data = BytesIO()
    with ZipFile(data, "w", ZIP_DEFLATED) as archive:
        archive.writestr("mimetype", MIME, compress_type=ZIP_STORED)
        archive.writestr("META-INF/manifest.xml", manifest)
        archive.writestr("content.xml", body)
        if styles is not None:
            archive.writestr("styles.xml", styles)
    return data.getvalue()


def check_odt_worker(binary):
    """A real ODT page with a searchable split marker, and PDF from the same input."""
    data = odt(extra='<text:p>A<text:s text:c="3"/><text:tab/>[[cite:Beta]]</text:p>')

    def render(mode, source):
        return subprocess.run(
            [binary, "--docx-page-worker", mode],
            input=source,
            capture_output=True,
            timeout=45,
            check=True,
        ).stdout

    frame = struct.pack("<I", len(data)) + data + struct.pack("<I", 0)
    stream = BytesIO(render("stream", frame))
    (length,) = struct.unpack("<I", stream.read(4))
    atlas = stream.read(length)
    if b"First [[cite:Alpha]] end" not in atlas:
        raise AssertionError("Missing ODT text or split citation")
    if b"A   \t[[cite:Beta]]" not in atlas:
        raise AssertionError("ODT spacing changed the citation offset")
    count, width, height, _ = struct.unpack("<IIIf", stream.read(16))
    raster = stream.read()
    if count != 1 or len(raster) != width * height * 4 or min(raster) >= 160:
        raise AssertionError("Invalid or blank ODT page")
    if not render("pdf", data).startswith(b"%PDF-"):
        raise AssertionError("Missing ODT PDF")
    # A full-page header can push the entire body off the paper. A missing
    # body must never be silently published as a successful PDF.
    styles = f"""<office:document-styles xmlns:office="{ODF}office:1.0"
      xmlns:text="{ODF}text:1.0" xmlns:style="{ODF}style:1.0"
      xmlns:fo="{ODF}xsl-fo-compatible:1.0" office:version="1.3">
      <office:automatic-styles><style:page-layout style:name="pm">
        <style:page-layout-properties fo:page-width="6in" fo:page-height="4in"
          fo:margin-top="0.5in" fo:margin-bottom="0.5in"/>
        <style:header-style><style:header-footer-properties fo:min-height="5in"/>
        </style:header-style>
      </style:page-layout></office:automatic-styles>
      <office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm">
        <style:header><text:p>Header</text:p></style:header>
      </style:master-page></office:master-styles></office:document-styles>"""
    blocked = subprocess.run(
        [binary, "--docx-page-worker", "pdf"],
        input=odt(styles=styles),
        check=False,
        capture_output=True,
        timeout=45,
    )
    if blocked.returncode == 0 or blocked.stdout:
        raise AssertionError("ODT with no space for its body produced a PDF")
    print("ODT page, split marker, PDF rendering and header limits passed")


def publish(binary, path):
    """Verify actual project, preview and save calls, then inspect the ODF independently."""
    import os
    from xml.etree import ElementTree as ET

    from test_word_drafts import HEADER, TITLES, verify_pdf

    root = path.parent
    original = path.read_bytes()
    subprocess.run(
        [binary, "--word-docx-check", path, root, "--draft"],
        env={**os.environ, "SCRINIUM_CONFIG_DIR": str(root / "config")},
        check=True,
        timeout=90,
    )
    if path.read_bytes() != original:
        raise AssertionError("App modified the authoring ODT")
    if list(root.glob("*.docx")) or list(root.glob("stale.*")):
        raise AssertionError("Unexpected DOCX conversion or stale publication")
    with ZipFile(path) as source, ZipFile(root / "formatted.odt") as copy:
        first = copy.infolist()[0]
        if first.filename != "mimetype" or first.compress_type != ZIP_STORED:
            raise AssertionError("Invalid ODF mimetype entry")
        thumbnail = "Thumbnails/thumbnail.png"
        manifest = "META-INF/manifest.xml"
        expected = {p for p in source.namelist() if not p.endswith("/")} - {thumbnail}
        if expected != {p for p in copy.namelist() if not p.endswith("/")}:
            raise AssertionError("Unrelated ODT parts were lost or added")
        if thumbnail.encode() in copy.read(manifest):
            raise AssertionError("Stale ODT thumbnail declaration")
        for part in expected - {"content.xml", manifest}:
            if source.read(part) != copy.read(part):
                raise AssertionError(f"Changed {part}")
        tree = ET.fromstring(copy.read("content.xml"))
        lines = ["".join(p.itertext()) for p in tree.iter(f"{{{ODF}text:1.0}}p")]
        if lines[:4] != [HEADER, "First (1) end", "Second (2)", "Repeat (1)"]:
            raise AssertionError(f"Incorrect ODT citations: {lines}")
        if not all(" ".join(lines[4:]).count(title) == 1 for title in TITLES):
            raise AssertionError("ODT bibliography must contain each cited work once")
    verify_pdf(binary, (root / "formatted.pdf").read_bytes())
    print("Saved ODT project, split citation, bibliography and PDF passed")


def exercise_odt(desktop, root):
    """Observe a saved replacement in the actual preview without focusing the editor."""
    import os
    import time
    from unittest.mock import patch

    from test_word_drafts import open_draft_preview

    root.mkdir()
    path = root / "original.odt"
    original = odt()
    path.write_bytes(original)
    publish(desktop.binary, path)
    with (
        patch.dict(os.environ, SCRINIUM_CONFIG_DIR=str(root / "config")),
        desktop.start(path=root / "library.sqlite3"),
    ):
        library = desktop.window()
        open_draft_preview(desktop, library)
        # During loading there is a status line at the top and a hint in the
        # center. Neither overlaps these two typeset bibliography entries.
        desktop.wait(
            "paper with ODT text",
            lambda: len(set(desktop.pixels(185, 180, 405, 122))) > 30,
        )

        def citations_selected():
            if min(desktop.pixels(122, 13, 3, 3)) < 65:
                return True
            # The paper can precede the interactive tab strip. Selecting
            # the same tab again cannot change the manuscript.
            desktop.click(154, 20)
            return False

        desktop.wait("ODT citation tab", citations_selected)

        def contains(text):
            desktop.copy("empty")
            desktop.click(920, 186)
            desktop.key("ctrl+a", "ctrl+c")
            time.sleep(0.12)
            return text in desktop.clipboard()

        desktop.wait("ODT bibliography", lambda: contains("Alpha sample"))
        revision = root / "saving.tmp"
        revision.write_bytes(odt("MissingKey"))
        revision.replace(path)
        desktop.wait("ODT unknown key", lambda: contains("[[cite:MissingKey]]"))
        path.write_bytes(original)
        desktop.wait("ODT restored", lambda: contains("Beta sample"))
        desktop.key("Escape")
        desktop.wait("ODT preview closed", lambda: desktop.window() == library)
    if path.read_bytes() != original:
        raise AssertionError("Preview changed ODT input")
    print("ODT hot reload, diagnosis and repaired preview passed")


def exercise_writer(binary, soffice, root):
    """Optional external check. Writer authors and reopens only synthetic files."""
    from test_word_drafts import HEADER, TITLES

    def convert(fmt, path):
        subprocess.run(
            [
                soffice,
                "--headless",
                "-env:UserInstallation=" + (root / "profile").as_uri(),
                "--convert-to",
                fmt,
                "--outdir",
                root,
                path,
            ],
            timeout=60,
            check=True,
        )

    text = root / "original.txt"
    text.write_text(
        f"{HEADER}\nFirst [[cite:Alpha]] end\nSecond [[cite:Beta]]\nRepeat [[cite:Alpha]]",
        encoding="utf-8-sig",
    )
    convert("odt", text)
    publish(binary, text.with_suffix(".odt"))
    convert("txt:Text (encoded):UTF8", root / "formatted.odt")
    lines = (root / "formatted.txt").read_text(encoding="utf-8-sig").splitlines()
    if lines[:4] != [HEADER, "First (1) end", "Second (2)", "Repeat (1)"] or not all(
        " ".join(lines[4:]).count(title) == 1 for title in TITLES
    ):
        raise AssertionError(f"Writer reopening ODT changed the result: {lines}")
    print("LibreOffice native ODT input and reopening the formatted copy passed")


if __name__ == "__main__":
    import argparse
    import tempfile
    from pathlib import Path

    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("--soffice")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        folder = Path(directory).resolve()
        if args.soffice:
            exercise_writer(args.binary.resolve(), args.soffice, folder)
        else:
            sample = folder / "sample.odt"
            sample.write_bytes(odt())
            publish(args.binary.resolve(), sample)
