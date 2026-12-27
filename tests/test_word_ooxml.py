"""Probe custom citation retention in the generated DOCX only. No Word automation."""

import argparse
import io
import posixpath
import re
import unittest
from xml.etree import ElementTree as ET
from zipfile import ZIP_DEFLATED, ZipFile

SCHEMAS = "http://schemas.openxmlformats.org/"
REL = SCHEMAS + "officeDocument/2006/relationships/"
W = "{" + SCHEMAS + "wordprocessingml/2006/main}"
DS = "{" + SCHEMAS + "officeDocument/2006/customXml}"
S = "urn:scrinium:fixture:citations"
DOCUMENT = "word/document.xml"
DATA = "customXml/item1.xml"
PROPS = "customXml/itemProps1.xml"
ITEM_ID = "{A63BC038-C42E-442A-A774-CEBCA8AF6389}"
SITES = [("a1", "A", "[1]"), ("b1", "B", "[2]"), ("a2", "A", "[1]")]
WORKS = {"A": "Cloud atlas", "B": "Rain atlas"}


def relationships(part):
    folder, name = posixpath.split(part)
    return posixpath.join(folder, "_rels", name + ".rels")


def fixture():
    def link(kind, target):
        return f"""<Relationships xmlns="{SCHEMAS}package/2006/relationships">
        <Relationship Id="rId1" Type="{REL}{kind}" Target="{target}"/></Relationships>"""

    body, data = [], []
    for work, title in WORKS.items():
        data.append(
            f'<work id="{work}" title="{title}" author="Test Archive" year="2024"/>'
        )
    for i, (site, work, text) in enumerate(SITES, 1):
        data.append(f'<site id="{site}" work="{work}"><display>{text}</display></site>')
        body.append(f"""<w:p><w:sdt><w:sdtPr>
        <w:id w:val="{i}"/><w:tag w:val="scrinium:{site}"/>
        <w:dataBinding w:storeItemID="{ITEM_ID}" w:prefixMappings="xmlns:s='{S}'"
            w:xpath="/s:citations[1]/s:site[{i}]/s:display[1]"/><w:text/>
        </w:sdtPr><w:sdtContent><w:r><w:t>{text}</w:t></w:r></w:sdtContent></w:sdt></w:p>""")
    return {
        "[Content_Types].xml": f"""<Types xmlns="{SCHEMAS}package/2006/content-types">
        <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
        <Default Extension="xml" ContentType="application/xml"/>
        <Override PartName="/{DOCUMENT}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
        <Override PartName="/{PROPS}" ContentType="application/vnd.openxmlformats-officedocument.customXmlProperties+xml"/>
        </Types>""",
        relationships(""): link("officeDocument", DOCUMENT),
        DOCUMENT: f'<w:document xmlns:w="{W[1:-1]}"><w:body>{"".join(body)}<w:sectPr/></w:body></w:document>',
        relationships(DOCUMENT): link("customXml", "../" + DATA),
        DATA: f'<citations xmlns="{S}" version="1">{"".join(data)}</citations>',
        relationships(DATA): link("customXmlProps", "itemProps1.xml"),
        PROPS: f"""<ds:datastoreItem xmlns:ds="{DS[1:-1]}" ds:itemID="{ITEM_ID}">
        <ds:schemaRefs><ds:schemaRef ds:uri="{S}"/></ds:schemaRefs></ds:datastoreItem>""",
    }


def write(destination, parts):
    with ZipFile(destination, "x", ZIP_DEFLATED) as doc:
        for path, xml in parts.items():
            doc.writestr(path, xml)


def require(valid, message):
    if not valid:
        raise ValueError(message)


def read(doc, path):
    require(
        path in doc.namelist() and doc.getinfo(path).file_size < 2**20,
        "Missing or oversized part",
    )
    xml = doc.read(path)
    require(b"<!DOCTYPE" not in xml.upper(), "Unexpected DTD")
    return ET.fromstring(xml)


def links(doc, source, kind):
    for rel in read(doc, relationships(source)):
        if rel.get("Type") == REL + kind:
            require(rel.get("TargetMode", "Internal") == "Internal", "External link")
            yield posixpath.normpath(
                posixpath.join(posixpath.dirname(source), rel.get("Target", ""))
            ).lstrip("/")


def check(source):
    with ZipFile(source) as doc:
        require(len(set(doc.namelist())) == len(doc.namelist()), "Duplicate ZIP part")
        (main,) = links(doc, "", "officeDocument")
        body = read(doc, main)
        # Word may create extra custom XML parts or renumber item files.
        items = [(p, read(doc, p)) for p in links(doc, main, "customXml")]
        ((path, citations),) = [
            item for item in items if item[1].tag == f"{{{S}}}citations"
        ]
        (props,) = links(doc, path, "customXmlProps")
        mime = "application/vnd.openxmlformats-officedocument.customXmlProperties+xml"
        overrides = read(doc, "[Content_Types].xml")
        types = {e.get("PartName"): e.get("ContentType") for e in overrides}
        require(types.get("/" + props) == mime, "Wrong content type")
        props_xml = read(doc, props)
        require(props_xml.get(DS + "itemID", "").upper() == ITEM_ID, "Wrong data store")
        require(citations.get("version") == "1", "Unknown format")
        works = citations.findall(f"{{{S}}}work")
        expected = [
            {"id": k, "title": v, "author": "Test Archive", "year": "2024"}
            for k, v in WORKS.items()
        ]
        require([work.attrib for work in works] == expected, "Changed public fields")
        sites = citations.findall(f"{{{S}}}site")
        controls = list(body.iter(W + "sdt"))
        require(len(controls) == len(sites) == len(SITES), "Missing or duplicate site")
        rows = zip(controls, sites, SITES, strict=True)
        for i, (control, site, (key, work, text)) in enumerate(rows, 1):
            require(site.get("id") == key and site.get("work") == work, "Wrong mapping")
            require(site.findtext(f"{{{S}}}display") == text, "Edited mapped display")
            (tag,) = control.findall(f"{W}sdtPr/{W}tag")
            require(tag.get(W + "val") == "scrinium:" + key, "Missing or pasted tag")
            (binding,) = control.findall(f"{W}sdtPr/{W}dataBinding")
            store = binding.get(W + "storeItemID", "").upper()
            require(store == ITEM_ID, "Detached binding")
            mapping = binding.get(W + "prefixMappings", "")
            prefix = re.search(
                r"xmlns:([\w.-]+)=['\"]" + re.escape(S) + "['\"]", mapping
            )
            require(prefix, "Unbound XPath prefix")
            xpath = binding.get(W + "xpath", "")
            p = prefix[1]
            require(
                xpath == f"/{p}:citations[1]/{p}:site[{i}]/{p}:display[1]",
                "Changed XPath",
            )
            runs = control.findall(f"{W}sdtContent//{W}t")
            require("".join(t.text or "" for t in runs) == text, "Edited visible text")


class Retention(unittest.TestCase):
    def test_saved_copy_with_new_part_numbers_prefixes_and_split_runs(self):
        original = io.BytesIO()
        write(original, fixture())
        initial = original.getvalue()
        with ZipFile(original) as doc:
            copy = {}
            for part in doc.namelist():
                xml = doc.read(part).decode().replace("1.xml", "7.xml")
                xml = xml.replace("rId1", "rId9").replace(
                    "[1]</w:t>", "[</w:t></w:r><w:r><w:t>1]</w:t>"
                )
                xml = xml.replace("xmlns:s=", "xmlns:cite=").replace("/s:", "/cite:")
                copy[part.replace("1.xml", "7.xml")] = ET.tostring(ET.fromstring(xml))
        duplicate = io.BytesIO()
        write(duplicate, copy)
        self.assertNotEqual(initial, duplicate.getvalue())
        check(duplicate)
        check(original)
        self.assertEqual(initial, original.getvalue())

    def test_paste_then_undo(self):
        parts = fixture()
        body = ET.fromstring(parts[DOCUMENT]).find(W + "body")
        paragraph = ET.tostring(body[0], encoding="unicode")
        pasted = parts[DOCUMENT].replace("<w:sectPr/>", paragraph + "<w:sectPr/>")
        doc = io.BytesIO()
        write(doc, {**parts, DOCUMENT: pasted})
        with self.assertRaises(ValueError):
            check(doc)
        undone = io.BytesIO()
        write(undone, {**parts, DOCUMENT: pasted.replace(paragraph, "")})
        check(undone)

    def test_incomplete_and_edited_citations_fail_closed(self):
        for part, old, new in [
            (DOCUMENT, "scrinium:a2", "scrinium:a1"),
            (DOCUMENT, "[1]", "[9]"),
            (DOCUMENT, "scrinium:b1", "scrinium:unknown"),
            (DOCUMENT, ITEM_ID, "{99999999-1111-2222-3333-444444444444}"),
            (DOCUMENT, "s:site[1]", "s:site[2]"),
            (DATA, 'id="b1"', 'id="b2"'),
            (DATA, 'version="1"', 'version="2"'),
            (DATA, "Cloud atlas", "Changed"),
            (DOCUMENT, "s:site[1]", "site[1]"),
            ("[Content_Types].xml", "customXmlProperties", "wrong"),
            (DATA, "[1]", "[9]"),
            (PROPS, ITEM_ID, "missing"),
            (relationships(DOCUMENT), "customXml/item1.xml", "customXml/gone.xml"),
            (relationships(DATA), "itemProps1.xml", "gone.xml"),
        ]:
            with self.subTest(part=part, old=old):
                parts = fixture()
                self.assertIn(old, parts[part])
                parts[part] = parts[part].replace(old, new, 1)
                copy = io.BytesIO()
                write(copy, parts)
                with self.assertRaises(ValueError):
                    check(copy)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    mode = cli.add_mutually_exclusive_group()
    mode.add_argument("--write-fixture", metavar="NEW_DOCX")
    mode.add_argument("--check", metavar="SAVED_COPY")
    args, extra = cli.parse_known_args()
    if args.write_fixture:
        write(args.write_fixture, fixture())
        check(args.write_fixture)
    elif args.check:
        check(args.check)
        print("Synthetic citation bindings retained.")
    else:
        unittest.main(argv=["test_word_ooxml", *extra])
