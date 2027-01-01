"""Exercise the add-in-free desktop path and verify its outputs independently."""

import os
import re
import subprocess
from xml.etree import ElementTree as ET
from zipfile import ZIP_DEFLATED, ZipFile

from test_word_documents import MAIN, SCHEMAS, W, paragraphs, relationship

HEADER = "\u539f\u7a3f & form [@somthing-comment]"
TITLES = ("Alpha sample", "Beta sample")


def write_draft(path, last="Alpha", *, extra=""):
    body = f"""
    <w:p><w:r><w:t>&#21407;&#31295; &amp; form [@somthing-comment]</w:t></w:r></w:p>
    <w:p><w:r><w:t>First [[cite:Al</w:t></w:r>
    <w:r><w:rPr><w:i/></w:rPr><w:t>pha]] end</w:t></w:r></w:p>
    <w:p><w:r><w:t>Second [[cite:Beta]]</w:t></w:r></w:p>
    <w:p><w:r><w:t>Repeat [[cite:{last}]]</w:t></w:r></w:p>{extra}"""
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


def exercise_page_links(desktop, ink):
    """Use displayed text positions, not citation ordinals."""

    def blue_mark(x):
        data = desktop.pixels(x, 310, 24, 30)
        return sum(b - r > 15 for r, b in zip(data[::3], data[2::3], strict=True)) > 20

    # Wait for the interactive citation overlay, then for the selection
    # highlight on the final word. A drag before the first hitbox is ready
    # leaves the page unselected and copying cannot recover it.
    desktop.wait("formatted first citation", lambda: blue_mark(274))
    desktop.copy("no selection")

    def selected_line():
        if blue_mark(336):
            return True
        desktop.drag(199, 363, 325)
        return False

    desktop.wait("selection through the last word", selected_line)
    desktop.key("ctrl+c")
    desktop.wait(
        "selected formatted text", lambda: "First (1) end" in desktop.clipboard()
    )
    desktop.click(285, 325)
    desktop.wait("page citation details", lambda: ink(1307, 113, 165))
    desktop.key("Escape")
    desktop.wait("full page restored", lambda: not ink(1307, 113, 165))
    desktop.key("ctrl+f")
    desktop.copy("@Alpha")
    desktop.key("ctrl+v", "Return")

    def marked(x, y):
        data = desktop.pixels(x, y, 28, 39)
        return (
            sum(
                r > 236 and g > 188 and b < 195
                for r, g, b in zip(data[::3], data[1::3], data[2::3], strict=True)
            )
            > 10
        )

    desktop.wait("page key search", lambda: marked(273, 360))
    desktop.key("Return")
    desktop.wait("second occurrence on paper", lambda: marked(310, 490))
    desktop.key("Escape")
    desktop.wait("paper after search", lambda: ink(185, 303, 214, 35))


def exercise_side_by_side(desktop, ink):
    """Float a narrow preview, like a window beside Word, then restore dwm."""
    from test_library_e2e import xdo

    preview = desktop.window()
    xdo("mousemove", "--window", preview, "140", "200")
    desktop.key("alt+shift+space")
    xdo("windowsize", preview, "540", "730")
    xdo("windowmove", preview, "50", "60")
    desktop.wait("fit manuscript width", lambda: ink(71, 110, 154, 20))
    desktop.key("ctrl+equal")
    desktop.wait("zoomed paper", lambda: not ink(82, 107, 120, 12))
    xdo("keydown", "Control_L", "click", "4", "keyup", "Control_L")
    desktop.wait("wheel zoom", lambda: ink(25, 132, 43, 9))
    desktop.key("ctrl+0")
    desktop.wait("actual size with line start visible", lambda: ink(70, 151, 48, 14))
    desktop.click(508, 683)
    desktop.wait("whole page", lambda: ink(82, 107, 120, 12))
    desktop.click(465, 683)
    desktop.wait("width restored", lambda: not ink(12, 52, 220))

    xdo("mousemove", "--window", preview, "140", "200")
    xdo("windowsize", preview, "400", "730")
    desktop.wait("narrow preview focus", lambda: desktop.window() == preview)
    desktop.wait("narrow header", lambda: ink(331, 8, 60))
    desktop.click(312, 20)
    desktop.wait("show update policy", lambda: ink(12, 52, 220))
    desktop.key("Escape")
    desktop.wait("collapse controls", lambda: not ink(12, 52, 220))
    desktop.click(362, 20)
    desktop.wait("show output options", lambda: ink(12, 79, 220))
    desktop.click(362, 20)
    desktop.wait("collapse output", lambda: not ink(12, 52, 220))
    xdo("mousemove", "--window", preview, "140", "200")
    desktop.key("alt+shift+space")
    desktop.wait(
        "preview maximized",
        lambda: "WIDTH=1600" in xdo("getwindowgeometry", "--shell", preview),
    )
    desktop.wait("wide page", lambda: ink(185, 240, 230, 200))


def exercise_narrow_diagnostics(desktop, ink):
    """A diagnostic must reveal the paragraph even when details fill the pane."""
    from test_library_e2e import xdo

    preview = desktop.window()
    xdo("mousemove", "--window", preview, "140", "200")
    desktop.key("alt+shift+space")
    xdo("windowsize", preview, "400", "730")
    xdo("windowmove", preview, "50", "60")
    desktop.wait("compact tabs", lambda: ink(331, 8, 60))
    desktop.click(85, 20)
    desktop.wait("valid and invalid markers", lambda: ink(122, 173, 122))
    desktop.click(131, 122)
    desktop.wait("full-width details", lambda: ink(318, 50, 72))
    desktop.click(241, 20)
    desktop.wait("narrow diagnostics", lambda: ink(41, 217))
    desktop.click(132, 196)
    desktop.wait(
        "diagnostic revealed behind drawer",
        lambda: ink(122, 173, 122) and not ink(318, 50, 72),
    )
    desktop.key("alt+shift+space")
    desktop.wait(
        "wide tabs",
        lambda: "WIDTH=1600" in xdo("getwindowgeometry", "--shell", preview),
    )


def open_draft_preview(desktop, library):
    # The window can already be visible while the project catalog is
    # loading. Opening then would select the standalone comparison.
    desktop.wait(
        "active manuscript project",
        lambda: min(desktop.pixels(774, 24, 58, 16)) < 80,
    )
    desktop.open_manuscript_preview(library)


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
        open_draft_preview(desktop, library)

        def ink(x, y, w=92, h=21):
            return len(set(desktop.pixels(x, y, w, h))) > 16

        exercise_page_links(desktop, ink)
        exercise_side_by_side(desktop, ink)

        # One paragraph with two Word runs is a single inline citation link.
        desktop.click(90, 20)
        desktop.wait("body with inline citations", lambda: ink(485, 111))
        desktop.click(539, 123)
        desktop.wait("project citation details", lambda: ink(1307, 113, 165))
        desktop.click(226, 20)
        desktop.wait("bibliography", lambda: ink(610, 82, 192))
        desktop.click(154, 20)

        def contains(text):
            desktop.copy("empty")
            desktop.click(920, 186)
            desktop.key("ctrl+a", "ctrl+c")
            time.sleep(0.12)
            return text in desktop.clipboard()

        desktop.wait("current draft", lambda: contains("Alpha sample"))
        if path.read_bytes() != original:
            raise AssertionError("Opening the comparison changed the document")

        # A truncated save must keep the last comparison and its screen
        # position but freeze all publication until a valid replacement.
        path.write_bytes(b"PK")
        # The blue "reading" banner can precede a retry. Wait for the red error.
        desktop.wait(
            "stale preview blocked", lambda: desktop.error_visible(215, 43, 350, 21)
        )
        if min(desktop.pixels(122, 13, 3, 3)) > 65 or not contains("Alpha sample"):
            raise AssertionError("Last good comparison disappeared or moved")
        saved = root / "new-revision.docx"
        write_draft(
            saved,
            "NotInProject",
            extra="<w:p><w:r><w:t>Invalid marker [[cite:A;</w:t></w:r></w:p>",
        )
        saved.replace(path)
        desktop.wait("newly missing work", lambda: contains("[[cite:NotInProject]]"))
        desktop.click(290, 20)
        desktop.wait("two localized diagnostics", lambda: ink(44, 217))
        desktop.click(1560, 196)

        def error_on_paper():
            data = desktop.pixels(310, 428, 210, 124)
            return (
                sum(
                    r > 235 and 160 < g < 216 and abs(g - b) < 12
                    for r, g, b in zip(data[::3], data[1::3], data[2::3], strict=True)
                )
                > 120
            )

        desktop.wait("unresolved marker on the paper", error_on_paper)
        desktop.click(290, 20)
        desktop.wait("diagnostics revisited", lambda: ink(44, 217))
        desktop.click(154, 197)
        desktop.wait("jump to highlighted paragraph", lambda: ink(487, 172, 172))
        desktop.click(154, 20)
        desktop.wait("unresolved after jump", lambda: contains("[[cite:NotInProject]]"))
        exercise_narrow_diagnostics(desktop, ink)
        desktop.click(154, 20)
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
        f"{HEADER}\nFirst [[cite:Alpha]] end\nSecond [[cite:Beta]]\nRepeat [[cite:Alpha]]",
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
