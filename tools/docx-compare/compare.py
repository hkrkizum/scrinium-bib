"""Audit two independent round trips using synthetic input only."""

import argparse
import base64
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
from xml.etree import ElementTree as ET
from zipfile import ZIP_DEFLATED, ZipFile

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tests"))
import test_word_documents as example

MAIN = example.MAIN
W = example.W
IMAGE = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGNgcOsGAAEbANJm+FQtAAAAAElFTkSuQmCC"
)
DRAWING = f"""<w:p><w:r><w:drawing
    xmlns:wp="{example.SCHEMAS}drawingml/2006/wordprocessingDrawing"
    xmlns:a="{example.SCHEMAS}drawingml/2006/main"
    xmlns:pic="{example.SCHEMAS}drawingml/2006/picture"
    xmlns:r="{example.OFFICE}relationships">
    <wp:inline><wp:extent cx="914400" cy="914400"/>
    <wp:docPr id="1" name="Image"/><a:graphic>
    <a:graphicData uri="{example.SCHEMAS}drawingml/2006/picture">
    <pic:pic><pic:nvPicPr><pic:cNvPr id="1" name="Image"/>
    <pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId2"/>
    <a:stretch><a:fillRect/></a:stretch></pic:blipFill>
    <pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="914400"/></a:xfrm>
    <a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>
    </a:graphicData></a:graphic></wp:inline>
    </w:drawing></w:r></w:p>"""


def fixture(path, paragraphs=1):
    with TemporaryDirectory() as folder:
        seed = Path(folder) / "seed.docx"
        example.write_document(seed, "grouped")
        with ZipFile(seed) as src:
            parts = {name: src.read(name).decode() for name in src.namelist()}
    prefix = (
        "<w:p><w:r><w:t>\u7814\u7a76 &amp; Research [@Ao</w:t></w:r>"
        "<w:r><w:rPr><w:i/></w:rPr><w:t>ki2024]</w:t></w:r></w:p>"
    )
    parts[MAIN] = parts[MAIN].replace(
        "<w:body>", "<w:body>" + prefix * paragraphs + DRAWING
    )
    rels = "word/_rels/document.xml.rels"
    parts[rels] = parts[rels].replace(
        "</Relationships>",
        f'<Relationship Id="rId2" Type="{example.OFFICE}relationships/image" '
        'Target="media/image1.png"/></Relationships>',
    )
    types = "[Content_Types].xml"
    parts[types] = parts[types].replace(
        "</Types>", '<Default Extension="png" ContentType="image/png"/></Types>'
    )
    with ZipFile(path, "x", ZIP_DEFLATED) as dst:
        for name, text in parts.items():
            dst.writestr(name, text)
        dst.writestr("word/media/image1.png", IMAGE)


def scan(path):
    with ZipFile(path) as doc:
        document = ET.fromstring(doc.read(MAIN))
        markers = []
        titles = []
        namespace = "{" + example.BIBLIOGRAPHY + "}"
        for name in doc.namelist():
            if name.startswith("customXml/") and name.endswith(".xml"):
                root = ET.fromstring(doc.read(name))
                for source in root.iter(namespace + "Source"):
                    tag = source.findtext(namespace + "Tag", "")
                    titles.append((tag, source.findtext(namespace + "Title", "")))
                    for node in source.findall(namespace + "Comments"):
                        markers.append((tag, node.text or ""))
        return {
            "markers": sorted(markers),
            "titles": sorted(titles),
            "paragraphs": example.paragraphs(document),
            "instructions": [
                " ".join((n.text or "").split()) for n in document.iter(W + "instrText")
            ],
            "images": sorted(
                doc.read(n) for n in doc.namelist() if n.startswith("word/media/")
            ),
            "drawings": len(list(document.iter(W + "drawing"))),
        }


def differences(before, after):
    return [key for key in before if before[key] != after[key]]


def compare(binaries, count):
    with TemporaryDirectory() as folder:
        path = Path(folder) / "example.docx"
        fixture(path, count)
        before = scan(path)
        print(f"Input {count} extra paragraphs, {path.stat().st_size} bytes")
        for engine in ["scrinium", "wordcraft"]:
            binary = binaries / engine
            output = path.with_name(engine + ".docx")
            peak = subprocess.check_output([binary, path, output], text=True).strip()
            after = scan(output)
            changed = differences(before, after)
            with ZipFile(path) as src, ZipFile(output) as dst:
                intact = sum(
                    n in dst.namelist() and src.read(n) == dst.read(n)
                    for n in src.namelist()
                )
                parts = len(src.namelist())
            # Verify that Scrinium still recognizes the newly serialized fields.
            verify = subprocess.run(
                [binaries / "scrinium", output, output.with_suffix(".verify.docx")],
                check=False,
                capture_output=True,
                text=True,
            )
            status = verify.stderr.strip() if verify.returncode else "OK"
            print(
                f"{engine} exe={binary.stat().st_size} B output={output.stat().st_size} B "
                f"peak={peak} KiB identical parts={intact}/{parts} "
                f"markers={len(after['markers'])} changed={changed} verify={status}"
            )
            if engine == "scrinium" and (
                changed or intact != parts or verify.returncode
            ):
                raise AssertionError("Unexpected change in standard copy")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binaries", type=Path)
    args = parser.parse_args()
    for count in (1, 1000):
        compare(args.binaries.resolve(), count)
