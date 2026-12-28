"""Read-only checks for the Aster/Birch trial, shared by COM and saved DOCX."""

import re
import unicodedata
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import BadZipFile, ZipFile
from zlib import error as ZlibError

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
B = "{http://schemas.openxmlformats.org/officeDocument/2006/bibliography}"
CUSTOM_XML = (
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml"
)
TITLES = {
    "Aster": "Aster: A fictional study of blue bookmarks",
    "Birch": "Birch: A fictional survey of paper maps",
}


def _normalize(value):
    return " ".join(unicodedata.normalize("NFKC", value).casefold().split())


def check_state(
    citations: list[str],
    sources: dict[str, str],
    bibliographies: list[str],
    expected: str,
    expect_list: bool,
) -> dict:
    """Check tags, current document sources and displayed titles independently."""
    if not "ABA".startswith(expected) or (expect_list and expected != "ABA"):
        raise ValueError("Unknown trial checkpoint")
    titles = {key[0]: _normalize(title) for key, title in TITLES.items()}
    results = [_normalize(value) for value in bibliographies]
    rendered = {
        key: sum(text.count(titles[key[0]]) for text in results) for key in TITLES
    }
    distinct = set(citations)
    issues = []
    if (
        len(citations) != len(expected)
        or len(distinct) != len(set(expected))
        or (expected == "ABA" and citations[0] != citations[2])
    ):
        issues.append("citation_pattern")
    if [_normalize(sources.get(tag, "")) for tag in citations] != [
        titles[key] for key in expected
    ]:
        issues.append("citation_source_mapping")
    if set(sources) != distinct:
        issues.append("document_source_set")
    if len(results) != int(expect_list):
        issues.append("bibliography_count")
    if any(count != int(expect_list) for count in rendered.values()):
        issues.append("bibliography_titles")
    return {
        "status": "FAIL" if issues else "PASS",
        "tags": list(citations),
        "citations": len(citations),
        "distinct_cited": len(distinct),
        "sources": len(sources),
        "uncited": len(set(sources) - distinct),
        "bibliographies": len(results),
        "rendered": rendered,
        "issues": issues,
    }


def citation_tag(code: str) -> str | None:
    """Read a single tag or return None for the bibliography. Reject other fields."""
    match = re.fullmatch(
        r'\s*(?:CITATION\s+("?)([a-z0-9_]+)\1|BIBLIOGRAPHY)'
        r"(?:\s+\\(?:l\s+[0-9]+|\*\s+MERGEFORMAT))*\s*",
        code,
        re.IGNORECASE | re.ASCII,
    )
    if not match:
        raise ValueError("Unsupported Word trial field code")
    return match[2]


def _read_xml(doc, name):
    if doc.getinfo(name).file_size > 4 * 1024 * 1024:
        raise ValueError("Oversized XML part")
    data = doc.read(name)
    if b"<!DOCTYPE" in data or b"\0" in data:
        raise ValueError("Unexpected XML encoding or DTD")
    return ET.fromstring(data.decode("utf-8-sig"))


def _sources(doc):
    # Follow the relationship so a detached or renumbered part cannot mask a failure.
    rels = _read_xml(doc, "word/_rels/document.xml.rels")
    parts = []
    for rel in rels:
        if rel.get("Type") != CUSTOM_XML:
            continue
        path = re.fullmatch(
            r"(?:\.\./|/)(customXml/item[0-9]+\.xml)", rel.get("Target", "")
        )
        if not path or rel.get("TargetMode", "Internal") != "Internal":
            raise ValueError("Unsupported custom XML relationship")
        root = _read_xml(doc, path[1])
        if root.tag == B + "Sources":
            parts.append(root)
    if len(parts) != 1:
        raise ValueError("Expected one Word document source list")
    sources, seen = {}, set()
    for source in parts[0]:
        if source.tag != B + "Source" or any(
            len(source.findall(B + key)) != 1 for key in ("Tag", "Title")
        ):
            raise ValueError("Malformed Word source")
        tag = source.findtext(B + "Tag")
        if not tag or tag.casefold() in seen:
            raise ValueError("Missing or duplicate source tag")
        seen.add(tag.casefold())
        sources[tag] = source.findtext(B + "Title")
    return sources


def _fields(body):
    """Join split runs, collecting display text only between separator and end."""
    unsupported = {
        W + name
        for name in (
            "fldSimple",
            "del",
            "ins",
            "moveFrom",
            "moveTo",
            "delInstrText",
            "txbxContent",
        )
    }
    state = "outside"
    code, result = [], []
    for node in body.iter():
        if node.tag in unsupported:
            raise ValueError("Unsupported Word trial markup")
        if node.tag == W + "fldChar":
            if node.get(W + "fldLock", "0") not in ("0", "off", "false"):
                raise ValueError("Locked Word trial field")
            kind = node.get(W + "fldCharType")
            if kind == "begin" and state == "outside":
                code, result, state = [], [], "code"
            elif kind == "separate" and state == "code":
                state = "result"
            elif kind == "end" and state == "result":
                yield citation_tag("".join(code)), "".join(result)
                state = "outside"
            else:
                raise ValueError("Malformed or nested Word field")
        elif node.tag == W + "instrText":
            if state != "code":
                raise ValueError("Unexpected field instruction")
            code.append(node.text or "")
        elif state == "result":
            if node.tag == W + "t":
                result.append(node.text or "")
            elif node.tag in (W + "p", W + "br", W + "cr", W + "tab"):
                result.append(" ")
    if state != "outside":
        raise ValueError("Incomplete Word trial field")


def inspect(path: Path) -> dict:
    """Validate a trusted, newly saved trial document without opening Word."""
    try:
        if path.stat().st_size > 16 * 1024 * 1024:
            raise ValueError("Oversized trial document")
        with ZipFile(path) as doc:
            names = doc.namelist()
            if len(names) > 256 or len(set(names)) != len(names):
                raise ValueError("Too many or duplicate DOCX parts")
            main = _read_xml(doc, "word/document.xml")
            sources = _sources(doc)
    except (
        BadZipFile,
        OSError,
        RuntimeError,
        ZlibError,
        KeyError,
        ET.ParseError,
    ) as exc:
        raise ValueError("Cannot read Word trial document") from exc
    body = main.find(W + "body")
    if main.tag != W + "document" or body is None:
        raise ValueError("Missing Word trial document body")
    citations, bibliographies = [], []
    for tag, text in _fields(body):
        if tag is None:
            bibliographies.append(text)
        elif text.strip():
            citations.append(tag)
        else:
            raise ValueError("Missing Word citation result")
    return check_state(citations, sources, bibliographies, "ABA", True)
