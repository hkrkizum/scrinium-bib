"""Render the section 8.1 manuscript offline using the real Rust exporter."""

import argparse
import json
import os
import shutil
import subprocess
from html.parser import HTMLParser
from pathlib import Path
from tempfile import TemporaryDirectory
from xml.etree import ElementTree
from zipfile import ZipFile

FIXTURES = Path(__file__).resolve().parent / "fixtures"
CITATIONS = [["study2024a", "study2024b"], ["group2025"], ["study2024a"]]
WORD = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"


class HtmlCitations(HTMLParser):
    def __init__(self):
        super().__init__()
        self.citations = []
        self.entries = []
        self.entry = None

    def handle_starttag(self, tag, attrs):
        attributes = dict(attrs)
        if "data-cites" in attributes:
            self.citations.append([])
        if attributes.get("role") == "doc-biblioref":
            self.citations[-1].append(attributes["href"].removeprefix("#ref-"))
        if "csl-entry" in attributes.get("class", "").split():
            self.entry = attributes["id"].removeprefix("ref-")
            self.entries.append([self.entry, ""])

    def handle_endtag(self, tag):
        if tag == "div":
            self.entry = None

    def handle_data(self, data):
        if "@study2024" in data or "@group2025" in data:
            raise AssertionError("Unresolved HTML citation")
        if self.entry is not None:
            self.entries[-1][1] += data


def docx_citations(path):
    with ZipFile(path) as archive:
        document = ElementTree.fromstring(archive.read("word/document.xml"))
    groups = []
    links = []
    entries = []
    # The three cited sentences share one paragraph. Separate them at the
    # Japanese full stop, then verify each hyperlink target, not year suffixes.
    for element in document.iter():
        if element.tag == WORD + "hyperlink":
            links.append(element.get(WORD + "anchor", "").removeprefix("ref-"))
        if element.tag == WORD + "t":
            text = element.text or ""
            if "@" in text:
                raise AssertionError("Unresolved DOCX citation")
            if "\u3002" in text and links:
                groups.append(links)
                links = []
        if element.tag == WORD + "bookmarkStart":
            name = element.get(WORD + "name", "")
            if name.startswith("ref-"):
                entries.append([name[4:], ""])
        if element.tag == WORD + "p":
            style = element.find(f"{WORD}pPr/{WORD}pStyle")
            if style is not None and style.get(WORD + "val") == "Bibliography":
                entries[-1][1] = "".join(t.text or "" for t in element.iter(WORD + "t"))
    if links:
        raise AssertionError("Unexpected trailing DOCX citation")
    return groups, entries


def verify(citations, entries, titles):
    if citations != CITATIONS:
        raise AssertionError(f"Wrong citation clusters: {citations}")
    if len(entries) != len(titles) or dict(entries).keys() != titles.keys():
        raise AssertionError("Expected exactly three unique references")
    bibliography = "\n".join(text for _, text in entries)
    for key, text in entries:
        if titles[key] not in text or bibliography.count(titles[key]) != 1:
            raise AssertionError(f"Incorrect bibliography for {key}")


def render(quarto, directory, env, records):
    shutil.copyfile(FIXTURES / "smoke.qmd", directory / "smoke.qmd")
    titles = {entry["id"]: entry["title"] for entry in records}
    for fmt in ("html", "docx"):
        # Enable links so both formats expose the keys actually resolved by citeproc.
        subprocess.run(
            [
                quarto,
                "render",
                "smoke.qmd",
                "--to",
                fmt,
                "-M",
                "link-citations:true",
                "--quiet",
                "--fail-if-warnings",
            ],
            cwd=directory,
            env=env,
            timeout=120,
            check=True,
        )
        if fmt == "html":
            page = HtmlCitations()
            page.feed((directory / "smoke.html").read_text(encoding="utf-8"))
            page.close()
            verify(page.citations, page.entries, titles)
        else:
            verify(*docx_citations(directory / "smoke.docx"), titles)
        print(f"{directory.name}/{fmt}: 3 clusters, 4 citations, 3 references")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exporter", type=Path)
    exporter = parser.parse_args().exporter.resolve(strict=True)
    quarto = shutil.which(os.environ.get("QUARTO_BIN", "quarto"))
    if not quarto:
        parser.error("Install Quarto or set QUARTO_BIN to the Quarto executable")
    expected = json.loads((FIXTURES / "references.json").read_text(encoding="utf-8"))
    with TemporaryDirectory() as tmp:
        env = dict(
            os.environ,
            HOME=tmp,
            XDG_CACHE_HOME=tmp,
            XDG_CONFIG_HOME=tmp,
            XDG_DATA_HOME=tmp,
        )
        for edition in ("original", "corrected"):
            directory = Path(tmp) / edition
            directory.mkdir()
            path = directory / "references.json"
            # Wait for the exporter to exit before starting either render.
            subprocess.run(
                [exporter, path, edition],
                cwd=directory,
                env=env,
                timeout=30,
                check=True,
            )
            if edition == "corrected":
                expected[0]["title"] += " (Revised)"
            if json.loads(path.read_text(encoding="utf-8")) != expected:
                raise AssertionError(
                    "Unexpected fields, missing data or changed citation keys"
                )
            render(Path(quarto).resolve(), directory, env, expected)


if __name__ == "__main__":
    main()
