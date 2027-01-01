"""Exercise the debug DOCX workflow with synthetic Word fields, without Office."""

import argparse
import hashlib
import re
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory
from xml.etree import ElementTree as ET
from zipfile import ZIP_DEFLATED, ZipFile

SCHEMAS = "http://schemas.openxmlformats.org/"
OFFICE = SCHEMAS + "officeDocument/2006/"
W = "{" + SCHEMAS + "wordprocessingml/2006/main}"
BIBLIOGRAPHY = OFFICE + "bibliography"
MAIN = "word/document.xml"
DATA = "customXml/item1.xml"
TITLES = ("Cloud atlas", "Rain atlas")


def source(number, title):
    fields = {
        "JournalName": "Example reports",
        "SourceType": "JournalArticle",
        "Title": title,
        "Year": "2024",
    }
    # Work::record hashes sorted, length-prefixed fields, then the author list.
    fingerprint = hashlib.sha256()

    def item(value):
        encoded = value.encode()
        fingerprint.update(len(encoded).to_bytes(8, "little"))
        fingerprint.update(encoded)

    for key, value in sorted(fields.items()):
        item(key)
        item(value)
    for value in ("", "River", "Ana"):
        item(value)

    tag = f"SCR{number}"
    marker = f"Scrinium:1:{'a' * 32}:{number}:{fingerprint.hexdigest()}:{tag}:"
    details = "".join(f"<b:{k}>{v}</b:{k}>" for k, v in fields.items())
    return f"""<b:Source><b:Tag>{tag}</b:Tag>{details}
        <b:Author><b:Author><b:NameList><b:Person>
        <b:Last>River</b:Last><b:First>Ana</b:First>
        </b:Person></b:NameList></b:Author></b:Author>
        <b:Comments>{marker}</b:Comments></b:Source>"""


def field(code):
    return f"""<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r>
        <w:r><w:instrText xml:space="preserve"> {code} </w:instrText></w:r>
        <w:r><w:fldChar w:fldCharType="separate"/></w:r>
        <w:r><w:t>Old result</w:t></w:r>
        <w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"""


def relationship(kind, target):
    return f"""<Relationships xmlns="{SCHEMAS}package/2006/relationships">
        <Relationship Id="rId1" Type="{OFFICE}relationships/{kind}" Target="{target}"/>
        </Relationships>"""


def write_document(path, kind="native", *, titles=TITLES):
    """Generate a native, grouped or mixed citation example at a new path."""
    codes = [rf"CITATION SCR{n} \l 1033" for n in (1, 2, 1)]
    if kind == "grouped":
        codes.append(r"CITATION SCR1 \m SCR2 \l 1033")
    elif kind == "cwyw":
        codes.append("ADDIN EN.CITE.DATA")
    elif kind == "zotero":
        codes.append("ADDIN ZOTERO_ITEM CSL_CITATION")
    elif kind != "native":
        raise ValueError(kind)
    body = "".join(field(code) for code in [*codes, "BIBLIOGRAPHY"])
    sources = "".join(source(i, title) for i, title in enumerate(titles, 1))
    parts = {
        "[Content_Types].xml": f"""<Types xmlns="{SCHEMAS}package/2006/content-types">
            <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
            <Default Extension="xml" ContentType="application/xml"/>
            <Override PartName="/{MAIN}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
            <Override PartName="/customXml/itemProps1.xml" ContentType="application/vnd.openxmlformats-officedocument.customXmlProperties+xml"/>
            </Types>""",
        "_rels/.rels": relationship("officeDocument", MAIN),
        MAIN: f"""<w:document xmlns:w="{W[1:-1]}"><w:body>
            <w:p><w:r><w:t>Example manuscript</w:t></w:r></w:p>
            {body}<w:sectPr/></w:body></w:document>""",
        "word/_rels/document.xml.rels": relationship("customXml", "../" + DATA),
        DATA: f'<b:Sources xmlns:b="{BIBLIOGRAPHY}">{sources}</b:Sources>',
        "customXml/_rels/item1.xml.rels": relationship(
            "customXmlProps", "itemProps1.xml"
        ),
        "customXml/itemProps1.xml": f"""<ds:datastoreItem xmlns:ds="{OFFICE}customXml"
            ds:itemID="{{6C0C9D5F-BFA2-45C4-AF9C-52114DA3FE96}}">
            <ds:schemaRefs><ds:schemaRef ds:uri="{BIBLIOGRAPHY}"/></ds:schemaRefs>
            </ds:datastoreItem>""",
    }
    with ZipFile(path, "x", ZIP_DEFLATED) as package:
        for name, content in parts.items():
            package.writestr(name, content)


def paragraphs(document):
    return [
        "".join(t.text or "" for t in p.iter(W + "t")) for p in document.iter(W + "p")
    ]


def check_outputs(original, output, grouped):
    with (
        ZipFile(original) as native,
        ZipFile(output / "word-standard.docx") as standard,
    ):
        if sorted(standard.namelist()) != sorted(native.namelist()):
            raise AssertionError("Word standard copy added or removed a DOCX part")
        for name in native.namelist():
            if standard.read(name) != native.read(name):
                raise AssertionError(f"Word standard copy changed {name}")
        original_doc = ET.fromstring(native.read(MAIN))
    with ZipFile(output / "csl.docx") as csl:
        doc = ET.fromstring(csl.read(MAIN))
        if [t.text for t in doc.iter(W + "instrText")] != [
            t.text for t in original_doc.iter(W + "instrText")
        ]:
            raise AssertionError("CSL copy lost a field instruction")
        begins = [
            f for f in doc.iter(W + "fldChar") if f.get(W + "fldCharType") == "begin"
        ]
        if len(begins) != 4 + grouped or not all(
            f.get(W + "fldLock") in ("1", "true", "on") for f in begins
        ):
            raise AssertionError("CSL copy did not lock each rendered field")
    rendered = paragraphs(doc)
    heading, first, second, repeat, *tail = rendered
    if (
        heading != "Example manuscript"
        or re.findall(r"\d+", first) != ["1"]
        or re.findall(r"\d+", second) != ["2"]
        or first != repeat
    ):
        raise AssertionError(f"Unexpected repeated citations: {rendered}")
    if grouped and re.findall(r"\d+", tail.pop(0)) != ["1", "2"]:
        raise AssertionError("Incomplete grouped citation")
    bibliography = " ".join(tail).lower()
    recovered = (output / "recovered.bib").read_text(encoding="utf-8").lower()
    for title in TITLES:
        if (
            bibliography.count(title.lower()) != 1
            or recovered.count(title.lower()) != 1
        ):
            raise AssertionError(
                f"Expected one bibliography and recovery entry for {title}"
            )
    with ZipFile(output / "submission.docx") as submission:
        static = ET.fromstring(submission.read(MAIN))
        if (
            paragraphs(static) != rendered
            or static.find(".//" + W + "fldChar") is not None
        ):
            raise AssertionError("Submission must preserve display and remove fields")
        if any(
            b"Scrinium:1:" in submission.read(name) for name in submission.namelist()
        ):
            raise AssertionError("Submission leaks source bindings")


def exercise_documents(binary, directory):
    """Keep all generated inputs and outputs below the caller's isolated root."""
    with TemporaryDirectory(prefix="word-documents-", dir=directory) as root:
        for kind in ("native", "grouped", "cwyw", "zotero"):
            path = Path(root) / f"{kind}.docx"
            output = Path(root) / kind
            output.mkdir()
            write_document(path, kind)
            before = path.read_bytes()
            result = subprocess.run(
                [binary, "--word-docx-check", path, output],
                timeout=30,
                check=False,
            )
            if path.read_bytes() != before:
                raise AssertionError(f"Modified the original {kind} document")
            if kind in ("cwyw", "zotero"):
                if result.returncode == 0 or (
                    output.exists() and any(output.iterdir())
                ):
                    raise AssertionError(
                        f"Mixed {kind} document must not produce outputs"
                    )
            else:
                result.check_returncode()
                check_outputs(path, output, kind == "grouped")
    print("Word standard copies, recovery and foreign citation protection passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    exercise_documents(parser.parse_args().binary.resolve(), None)


def show_document(desktop, library, path, title):
    """Wait until the current comparison can be verified through its clipboard."""
    import time

    from test_writing_e2e import wait_for_control

    desktop.open_manuscript_preview(library)

    # The path input is disabled until the style catalog has loaded.
    def catalog_ready():
        region = desktop.pixels(119, 148, 183, 22)
        return region if len(set(region)) > 16 else None

    def focused():
        # The focus border is outside the blinking insertion caret.
        border = desktop.pixels(99, 107, 8, 30)
        return border if min(border[::3]) < 70 else None

    wait_for_control(desktop, "Word style selector", catalog_ready)
    desktop.click(205, 121)
    wait_for_control(desktop, "manuscript path focus", focused)
    desktop.copy(str(path))
    desktop.wait("path on clipboard", lambda: desktop.clipboard() == str(path))
    desktop.key("ctrl+a", "ctrl+v")
    # The gray placeholder can be visible while paste is still pending.
    desktop.wait(
        "manuscript path entered",
        lambda: min(desktop.pixels(116, 115, 145, 16)[::3]) < 60,
    )
    desktop.key("Return")

    def contains(text):
        desktop.click(913, 267)
        desktop.key("ctrl+a", "ctrl+c")
        time.sleep(0.15)
        return text in desktop.clipboard()

    desktop.wait("rendered Word preview", lambda: contains(title))


def exercise_panel(desktop):
    """Open the header menu on an empty library and read a real comparison."""

    path = Path.home() / "preview.docx"
    write_document(path)
    original = path.read_bytes()
    with desktop.start():
        library = desktop.window()
        show_document(desktop, library, path, "Cloud atlas")
        desktop.key("Escape")
        desktop.wait("Word comparison closed", lambda: desktop.window() == library)
    if path.read_bytes() != original:
        raise AssertionError("Word comparison changed the original")
    print("Word manuscript comparison opened and rendered from the header menu")
