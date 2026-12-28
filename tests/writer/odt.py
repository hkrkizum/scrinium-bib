"""Check Writer's saved ODT fixture without using the live UNO process."""

from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile

OFFICE = "{urn:oasis:names:tc:opendocument:xmlns:office:1.0}"
TEXT = "{urn:oasis:names:tc:opendocument:xmlns:text:1.0}"
START = TEXT + "reference-mark-start"
END = TEXT + "reference-mark-end"


def _paragraph(node, marks):
    # Keep one cursor across span boundaries. The tail of an end marker is
    # part of the paragraph but lies outside the range.
    parts = []
    active = None
    offset = 0

    def visit(element):
        nonlocal active, offset
        tag = element.tag
        if tag == START:
            name = element.get(TEXT + "name")
            if not name or active is not None or name in marks:
                raise ValueError("Unnamed, nested or duplicate reference mark")
            active, offset = name, len(parts)
        elif tag == END:
            if active is None or active != element.get(TEXT + "name"):
                raise ValueError("Mismatched reference mark")
            value = "".join(parts[offset:])
            if not value:
                raise ValueError("Empty reference range")
            marks[active] = value
            active = None
        elif tag == TEXT + "reference-mark":
            raise ValueError("Expected a range, got a point mark")
        elif tag == TEXT + "s":
            parts.append(" " * int(element.get(TEXT + "c", "1")))
        elif tag == TEXT + "tab":
            parts.append("\t")
        elif tag == TEXT + "line-break":
            parts.append("\n")
        else:
            parts.append(element.text or "")
            for child in element:
                visit(child)
                parts.append(child.tail or "")

    visit(node)
    if active is not None:
        raise ValueError("Unclosed reference mark")
    return "".join(parts)


def inspect(path: Path) -> tuple[str, dict[str, str]]:
    """Return fixture text and reference ranges in document order."""
    with ZipFile(path) as package:
        root = ET.fromstring(package.read("content.xml"))
    body = root.find(f"{OFFICE}body/{OFFICE}text")
    if body is None:
        raise ValueError("Missing Writer body")
    marks = {}
    paragraphs = [
        _paragraph(node, marks)
        for node in body.iter()
        if node.tag in (TEXT + "p", TEXT + "h")
    ]
    return "\n".join(paragraphs), marks
