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
Q2_ALIAS = "q266d8055c0b1dd795"
WORD = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"


class HtmlCitations(HTMLParser):
    def __init__(self):
        super().__init__()
        self.citations = []
        self.text = []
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
        self.text.append(data)
        if "@study2024" in data or "@group2025" in data:
            raise AssertionError("Unresolved HTML citation")
        if self.entry is not None:
            self.entries[-1][1] += data


def docx_citations(path, titles):
    with ZipFile(path) as archive:
        document = ElementTree.fromstring(archive.read("word/document.xml"))
    groups = []
    links = []
    entries = []
    bookmark = None
    aliases = {}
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
            bookmark = element.get(WORD + "name", "")
        if element.tag == WORD + "p":
            style = element.find(f"{WORD}pPr/{WORD}pStyle")
            if style is not None and style.get(WORD + "val") == "Bibliography":
                text = "".join(t.text or "" for t in element.iter(WORD + "t"))
                if not bookmark:
                    raise AssertionError("Missing bibliography bookmark")
                key = bookmark.removeprefix("ref-")
                # New Pandoc writers replace non-portable bookmark names with
                # opaque identifiers. Resolve each link via its actual target.
                if bookmark.startswith("_"):
                    matches = [
                        k
                        for k, title in titles.items()
                        if title in " ".join(text.split())
                    ]
                    if len(matches) != 1 or bookmark in aliases:
                        raise AssertionError("Ambiguous bibliography bookmark")
                    aliases[bookmark] = key = matches[0]
                entries.append([key, text])
                bookmark = None
    if links:
        raise AssertionError("Unexpected trailing DOCX citation")
    return [[aliases.get(k, k) for k in group] for group in groups], entries


def verify(citations, entries, titles):
    first = Q2_ALIAS if Q2_ALIAS in titles else "study2024a"
    if citations != [[first, "study2024b"], ["group2025"], [first]]:
        raise AssertionError(f"Wrong citation clusters: {citations}")
    if len(entries) != len(titles) or dict(entries).keys() != titles.keys():
        raise AssertionError("Expected exactly three unique references")
    # An HTML writer may wrap words at a space inside a no-case title span.
    entries = [(key, " ".join(text.split())) for key, text in entries]
    bibliography = "\n".join(text for _, text in entries)
    for key, text in entries:
        if titles[key] not in text or bibliography.count(titles[key]) != 1:
            raise AssertionError(f"Incorrect bibliography for {key}")


def render(renderer, use_pandoc, directory, env, records, bibliography):
    source = (FIXTURES / "smoke.qmd").read_text(encoding="utf-8")
    q2 = records[0]["id"] == Q2_ALIAS
    if q2:
        source = source.replace("@study2024a", f"@{Q2_ALIAS}")
        source = source.replace("bibliography:", "lang: ja\nbibliography:", 1)
    (directory / "smoke.qmd").write_text(
        source.replace("references.json", bibliography.name), encoding="utf-8"
    )
    titles = {entry["id"]: entry["title"] for entry in records}
    for fmt in ("html", "docx"):
        # Enable links so both formats expose the keys actually resolved by citeproc.
        args = (
            ["--from", "markdown", "--citeproc", "smoke.qmd", "-o", f"smoke.{fmt}"]
            if use_pandoc
            else ["render", "smoke.qmd", "--to", fmt, "--quiet"]
        )
        subprocess.run(
            [
                renderer,
                *args,
                "-M",
                "link-citations:true",
                "--strict" if q2 else "--fail-if-warnings",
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
            verify(*docx_citations(directory / "smoke.docx", titles), titles)
        print(
            f"{directory.parent.name}/{directory.name}/{fmt}: 3 clusters, 4 citations, 3 references"
        )


def check_public_labels(renderer, directory, env, pandoc):
    """Resolve the shipped Lua filter before citeproc, never by the author's hint."""
    first = "rsehp42w6ebgxhjaw7z3sc5xfbm"
    second = "raaaaaaaaaaaaaaaaaaaaaaaaaa"
    rows = [
        {"id": key, "type": "book", "title": title}
        for key, title in [(first, "Test One"), (second, "Test Two")]
    ]
    (directory / "public.json").write_text(json.dumps(rows), encoding="utf-8")
    script = FIXTURES.parents[1] / "crates/reference-citation/src/quarto/scrinium.lua"
    shutil.copyfile(script, directory / script.name)
    ja = "\u5c71\u7530-2026"
    manuscript = (
        "---\nbibliography: public.json\nlink-citations: true\n"
        "filters: [scrinium.lua]\n---\n\n"
        f"1 [@{{{first}--{ja}}}]\u3002\n"
        f"2 [@{{{first}--Yamada-2026}}]\u3002\n"
        f"3 [@{{{second}--{ja}}}, p. 42]\u3002\n"
    )
    (directory / "public.qmd").write_text(manuscript, encoding="utf-8")
    for fmt in ("html", "docx"):
        output = directory / f"public.{fmt}"
        args = (
            [
                "-f",
                "markdown",
                "--lua-filter=scrinium.lua",
                "--citeproc",
                "--fail-if-warnings",
                "public.qmd",
                "-o",
                output.name,
            ]
            if pandoc
            else ["render", "public.qmd", "-t", fmt, "--strict", "--no-execute"]
        )
        subprocess.run(
            [renderer, *args], cwd=directory, env=env, check=True, timeout=120
        )
        if fmt == "html":
            raw = output.read_text(encoding="utf-8")
            page = HtmlCitations()
            page.feed(raw)
            page.close()
            visible = "".join(page.text)
            links, entries = page.citations, page.entries
        else:
            with ZipFile(output) as archive:
                raw = archive.read("word/document.xml").decode()
            visible = "".join(ElementTree.fromstring(raw).itertext())
            titles = {row["id"]: row["title"] for row in rows}
            links, entries = docx_citations(output, titles)
        if links != [[first], [first], [second]] or len(entries) != 2:
            raise AssertionError(f"Unexpected {fmt} targets: {links}, {entries}")
        if ja in raw or "Yamada-2026" in raw or "42" not in visible:
            raise AssertionError(f"Label leak or missing page in {fmt}")
        print(f"public/{fmt}: 3 citations, 2 permanent IDs")


def check_continuations(exporter, pandoc, directory, env):
    """Compare occurrences with Pandoc on a trusted fixture, including repeats."""
    source = FIXTURES / "continued.qmd"
    output = subprocess.check_output(
        [pandoc, "--from", "markdown", "--to", "json", source],
        cwd=directory,
        env=env,
        timeout=30,
    )
    # Definitions are inlined at the footnote reference in Pandoc's tree.
    # Compare the multiset rather than imposing the source order on it.
    citations = []

    def collect(obj):
        if "citationId" in obj:
            citations.append(obj["citationId"])
        return obj

    json.loads(output, object_hook=collect)
    scanned = json.loads(
        subprocess.check_output(
            [exporter, source, "scan"], cwd=directory, env=env, timeout=30
        )
    )
    expected = ["group2025"] * 3 + ["study2024a"] * 6 + ["study2024b"] * 6
    if sorted(citations) != expected or sorted(scanned) != expected:
        raise AssertionError(f"Continuation mismatch: {citations}, {scanned}")
    print("Continuations, adjacent keys, examples and literal blocks agree with Pandoc")


def read_locators(exporter, pandoc, directory, env):
    """Read the exports with Pandoc's actual bibliographic readers."""
    for dialect, reader, filename in (
        ("csl_json", "csljson", "locations.json"),
        ("bib_latex", "biblatex", "locations-biblatex.bib"),
        ("bib_tex", "bibtex", "locations-bibtex.bib"),
    ):
        path = directory / filename
        subprocess.run(
            [exporter, path, "locators", dialect],
            cwd=directory,
            env=env,
            timeout=30,
            check=True,
        )
        output = subprocess.check_output(
            [pandoc, "--from", reader, "--to", "csljson", "--fail-if-warnings", path],
            cwd=directory,
            env=env,
            timeout=30,
        )
        articles = {row["id"]: row for row in json.loads(output)}
        for key, issue, page in [
            ("study2024a", None, None),
            ("study2024b", "3", "85-90"),
        ]:
            row = articles[key]
            if (row.get("issue"), row.get("page")) != (issue, page):
                raise AssertionError(f"Changed issue or page in {dialect}: {row}")
            # Some Pandoc versions ignore eid. CSL JSON is lossless.
            allowed = ("e12345",) if reader == "csljson" else ("e12345", None)
            if row.get("number") not in allowed:
                raise AssertionError(f"Changed article number in {dialect}: {row}")
        print(f"{dialect}: Pandoc issue and page semantics verified")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exporter", type=Path)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument(
        "--q2", action="store_true", help="Render a legacy Japanese key with Quarto 2"
    )
    modes.add_argument(
        "--pandoc", action="store_true", help="Test citeproc directly without Quarto"
    )
    args = parser.parse_args()
    exporter = args.exporter.resolve(strict=True)
    executable = "pandoc" if args.pandoc else os.environ.get("QUARTO_BIN", "quarto")
    if args.q2:
        executable = os.environ.get("Q2_BIN", "q2")
    renderer = shutil.which(executable)
    if not renderer:
        parser.error(f"Install {executable} or provide a valid path")
    expected = json.loads((FIXTURES / "references.json").read_text(encoding="utf-8"))
    if args.q2:
        expected[0]["id"] = Q2_ALIAS
    with TemporaryDirectory() as tmp:
        env = dict(
            os.environ,
            HOME=tmp,
            XDG_CACHE_HOME=tmp,
            XDG_CONFIG_HOME=tmp,
            XDG_DATA_HOME=tmp,
        )
        if args.pandoc or args.q2:
            check_public_labels(Path(renderer).resolve(), Path(tmp), env, args.pandoc)
        if args.pandoc:
            check_continuations(exporter, renderer, Path(tmp), env)
            read_locators(exporter, renderer, Path(tmp), env)
        for edition in ("original", "corrected"):
            if edition == "corrected":
                expected[0]["title"] += " (Revised)"
            for dialect, suffix in (
                ("csl_json", "json"),
                ("bib_latex", "bib"),
                ("bib_tex", "bib"),
            ):
                directory = Path(tmp) / edition / dialect
                directory.mkdir(parents=True)
                path = directory / f"references.{suffix}"
                # Wait for the exporter to exit before starting either render.
                export = [exporter, path, edition, dialect]
                if args.q2:
                    export.append("legacy")
                subprocess.run(
                    export,
                    cwd=directory,
                    env=env,
                    timeout=30,
                    check=True,
                )
                data = path.read_text(encoding="utf-8")
                if "PRIVATE" in data:
                    raise AssertionError("Private data exported")
                if suffix == "json" and json.loads(data) != expected:
                    raise AssertionError(
                        "Unexpected fields, missing data or changed citation keys"
                    )
                render(
                    Path(renderer).resolve(),
                    args.pandoc,
                    directory,
                    env,
                    expected,
                    path,
                )


if __name__ == "__main__":
    main()
