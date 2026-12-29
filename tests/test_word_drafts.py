"""Exercise the add-in-free desktop path and verify its outputs independently."""

import os
import re
import subprocess
from xml.etree import ElementTree as ET
from zipfile import ZIP_DEFLATED, ZipFile

from test_word_documents import MAIN, SCHEMAS, W, paragraphs, relationship

HEADER = "\u539f\u7a3f & form"
TITLES = ("Alpha sample", "Beta sample")


def write_draft(path, last="Alpha", *, extra=""):
    body = f"""
    <w:p><w:r><w:t>&#21407;&#31295; &amp; form</w:t></w:r></w:p>
    <w:p><w:r><w:t>First [@Al</w:t></w:r>
    <w:r><w:rPr><w:i/></w:rPr><w:t>pha] end</w:t></w:r></w:p>
    <w:p><w:r><w:t>Second [@Beta]</w:t></w:r></w:p>
    <w:p><w:r><w:t>Repeat [@{last}]</w:t></w:r></w:p>{extra}"""
    parts = {
        "[Content_Types].xml": f"""<Types xmlns="{SCHEMAS}package/2006/content-types">
            <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
            <Default Extension="xml" ContentType="application/xml"/>
            <Override PartName="/{MAIN}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
            </Types>""",
        "_rels/.rels": relationship("officeDocument", MAIN),
        MAIN: f"""<w:document xmlns:w="{W[1:-1]}"><w:body>{body}
            <w:sectPr/></w:body></w:document>""",
    }
    with ZipFile(path, "w", ZIP_DEFLATED) as archive:
        for name, xml in parts.items():
            archive.writestr(name, xml)


def verify_copies(root):
    expected = None
    for name in ("word-standard", "csl", "submission"):
        with ZipFile(root / f"{name}.docx") as archive:
            doc = ET.fromstring(archive.read(MAIN))
            lines = paragraphs(doc)
            if expected is None:
                expected = lines
            if lines != expected or lines[0] != HEADER:
                raise AssertionError(f"Unexpected text in {name}: {lines}")
            if not (
                re.fullmatch(r"First \D*1\D* end", lines[1])
                and re.fullmatch(r"Second \D*2\D*", lines[2])
                and re.fullmatch(r"Repeat \D*1\D*", lines[3])
                and all(" ".join(lines[4:]).count(t) == 1 for t in TITLES)
            ):
                raise AssertionError(f"Incorrect repeated citation: {lines}")
            fields = [x.text.strip() for x in doc.iter(W + "instrText")]
            data = b"".join(archive.read(part) for part in archive.namelist())
            if name == "submission":
                if fields or b"Scrinium:1:" in data or list(doc.iter(W + "fldChar")):
                    raise AssertionError("Submission retained citation bindings")
                continue
            if (
                sum(f.startswith("CITATION ") for f in fields) != 3
                or fields.count("BIBLIOGRAPHY") != 1
                or data.count(b"Scrinium:1:") != 2
            ):
                raise AssertionError(f"Incorrect fields or source bindings: {fields}")
            starts = [
                f
                for f in doc.iter(W + "fldChar")
                if f.get(W + "fldCharType") == "begin"
            ]
            for item in starts:
                locked = item.get(W + "fldLock") in ("1", "true", "on")
                if locked != (name == "csl"):
                    raise AssertionError("Incorrect field lock")


def exercise_drafts(binary, root):
    root.mkdir()
    original = root / "original.docx"
    write_draft(original)
    publish(binary, original)


def verify_pdf(binary, pdf):
    from io import BytesIO

    from test_distribution import frame, reply

    request = frame(len(pdf)) + pdf + frame({"Page": {"index": 0, "width": 800}})
    result = subprocess.run(
        [binary, "--pdf-render-worker"],
        input=request,
        capture_output=True,
        check=True,
        timeout=20,
    )
    stream = BytesIO(result.stdout)
    if reply(stream) != {"Ready": 1}:
        raise AssertionError("Unexpected number of pages in the sample")
    text = reply(stream)["Image"]["text"]
    expected = [HEADER, "First (1) end", "Second (2)", "Repeat (1)"]
    if not (
        " ".join(expected) in " ".join(text.split())
        and all(text.count(title) == 1 for title in TITLES)
    ):
        raise AssertionError(f"WordCraft PDF text mismatch: {text}")


def publish(binary, original):
    root = original.parent
    before = original.read_bytes()
    subprocess.run(
        [binary, "--word-docx-check", original, root, "--draft"],
        env={**os.environ, "SCRINIUM_CONFIG_DIR": str(root / "config")},
        check=True,
        timeout=45,
    )
    if original.read_bytes() != before:
        raise AssertionError("Draft changed during publication")
    verify_copies(root)
    pdf = (root / "formatted.pdf").read_bytes()
    if not pdf.startswith(b"%PDF-") or not pdf.strip().endswith(b"%%EOF"):
        raise AssertionError("WordCraft did not produce a PDF")
    verify_pdf(binary, pdf)
    if (root / "stale.pdf").exists():
        raise AssertionError("A stale preview exported a PDF")
    print("Draft project, repeated citation, output, reopen and safety checks passed")


def exercise_draft_panel(desktop, root):
    """A saved change invalidates the comparison and can be fixed in Word."""
    import time
    from unittest.mock import patch

    path = root / "original.docx"
    original = path.read_bytes()
    with (
        patch.dict(os.environ, SCRINIUM_CONFIG_DIR=str(root / "config")),
        desktop.start(path=root / "library.sqlite3"),
    ):
        library = desktop.window()
        time.sleep(0.5)
        desktop.click(1250, 30)
        time.sleep(0.45)
        desktop.click(1290, 185)
        desktop.wait("draft comparison window", lambda: desktop.window() != library)
        time.sleep(0.5)

        def ink(x, y, w=92, h=21):
            return len(set(desktop.pixels(x, y, w, h))) > 16

        # One paragraph with two Word runs is a single inline citation link.
        desktop.wait("body with inline citations", lambda: ink(75, 312))
        desktop.click(100, 322)
        desktop.wait("project citation details", lambda: ink(1280, 339, 165))
        desktop.click(185, 244)
        desktop.wait("bibliography", lambda: ink(236, 280))
        desktop.click(315, 244)
        desktop.wait("page proof controls", lambda: ink(120, 295, 140))
        desktop.wait("rendered manuscript on paper", lambda: ink(190, 498, 225, 200))
        desktop.click(106, 244)

        def contains(text):
            desktop.copy("empty")
            desktop.click(920, 343)
            desktop.key("ctrl+a", "ctrl+c")
            time.sleep(0.12)
            return text in desktop.clipboard()

        desktop.wait("current draft", lambda: contains("Alpha sample"))
        if path.read_bytes() != original:
            raise AssertionError("Opening the comparison changed the document")
        # A truncated save must keep the last comparison and its screen
        # position but freeze all publication until a valid replacement.
        path.write_bytes(b"PK")
        desktop.wait(
            "stale preview blocked", lambda: min(desktop.pixels(18, 854, 3, 3)) > 100
        )
        time.sleep(0.5)
        if min(desktop.pixels(72, 241, 3, 3)) > 65 or not contains("Alpha sample"):
            raise AssertionError("Last good comparison disappeared or moved")
        saved = root / "new-revision.docx"
        write_draft(
            saved,
            "NotInProject",
            extra="<w:p><w:r><w:t>Invalid marker [@A;</w:t></w:r></w:p>",
        )
        saved.replace(path)
        desktop.wait("newly missing work", lambda: contains("@NotInProject"))
        desktop.click(260, 244)
        desktop.wait("two localized diagnostics", lambda: ink(44, 440))
        desktop.click(154, 418)
        desktop.wait("jump to highlighted paragraph", lambda: ink(80, 378, 172))
        desktop.click(106, 244)
        desktop.wait("unresolved after jump", lambda: contains("@NotInProject"))
        path.write_bytes(original)
        desktop.wait("repaired reference", lambda: contains("Alpha sample"))
        desktop.key("Escape")
        desktop.wait("draft window closed", lambda: desktop.window() == library)
    if path.read_bytes() != original:
        raise AssertionError("Monitoring wrote to the manuscript")
    print("Word saved changes, unresolved key and repaired preview passed")


def exercise_writer(binary, soffice, root):
    """Use a separate profile for both conversions. Never open personal files."""

    def convert(fmt, *files):
        subprocess.run(
            [
                soffice,
                "--headless",
                "-env:UserInstallation=" + (root / "profile").as_uri(),
                "--convert-to",
                fmt,
                "--outdir",
                root,
                *files,
            ],
            check=True,
            timeout=60,
        )

    text = root / "original.txt"
    text.write_text(
        f"{HEADER}\nFirst [@Alpha] end\nSecond [@Beta]\nRepeat [@Alpha]",
        encoding="utf-8-sig",
    )
    convert("docx", text)
    original = text.with_suffix(".docx")
    publish(binary, original)
    with ZipFile(original) as source, ZipFile(root / "submission.docx") as copy:
        if set(source.namelist()) != set(copy.namelist()) or any(
            source.read(name) != copy.read(name)
            for name in source.namelist()
            if name != MAIN
        ):
            raise AssertionError("Submission changed unrelated parts")
    outputs = [root / f"{name}.docx" for name in ("csl", "word-standard", "submission")]
    convert("txt:Text (encoded):UTF8", *outputs)
    for path in outputs:
        visible = path.with_suffix(".txt").read_text(encoding="utf-8-sig")
        if (
            not visible.startswith(HEADER)
            or re.findall(
                r"^(?:First|Second|Repeat) [^\d\n]*(\d+)", visible, re.MULTILINE
            )
            != ["1", "2", "1"]
            or not all(visible.count(title) == 1 for title in TITLES)
        ):
            raise AssertionError(f"Unexpected Writer display in {path.name}: {visible}")
    print("LibreOffice input, three outputs and unchanged package parts passed")


if __name__ == "__main__":
    import argparse
    import tempfile
    from pathlib import Path

    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("--soffice", default="soffice")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        exercise_writer(args.binary.resolve(), args.soffice, Path(directory).resolve())
