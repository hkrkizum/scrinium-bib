"""Offline smoke checks for the repository's Markdown and tutorial assets."""

import re
import unittest
from pathlib import Path
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
DOCS = ROOT / "docs"
PUBLIC_ID = r"r[a-z2-7]{25}[aeimquy4]"


def scan(text):
    """Read the ATX headings and inline links (including images) used in docs."""
    headings = set()
    links = []
    fence = None
    for number, line in enumerate(text.splitlines(), 1):
        if fence:
            if line.strip() == fence:
                fence = None
            continue
        if match := re.match(r" {0,3}(`{3,}|~{3,})", line):
            fence = match[1]
            continue
        if match := re.match(r"^#{1,6}\s+(.+)", line):
            title = re.sub(r"[^\w -]", "", match[1].strip().lower())
            base = slug = title.replace(" ", "-")
            suffix = 0
            while slug in headings:
                suffix += 1
                slug = f"{base}-{suffix}"
            headings.add(slug)
        line = re.sub(r"`[^`]*`", "", line)
        for ref in re.findall(r"\]\(([^\s)]+)", line):
            if not urlsplit(ref).scheme and not ref.startswith("//"):
                links.append((number, ref))
    return headings, links


def check_link(path, ref, pages):
    link = urlsplit(ref)
    target = (path.parent / unquote(link.path)).resolve() if link.path else path
    if not target.is_relative_to(ROOT) or not target.exists():
        raise AssertionError("Missing or out-of-tree link target")
    if link.fragment and target.suffix == ".md":
        headings = pages[target][0] if target in pages else scan(target.read_text())[0]
        if unquote(link.fragment) not in headings:
            raise AssertionError("Unknown Markdown heading")
    elif line := re.fullmatch(r"L(\d+)", link.fragment):
        with target.open("rb") as source:
            if not 1 <= int(line[1]) <= sum(1 for _ in source):
                raise AssertionError("Source line outside file")
    if target.suffix == ".png":
        with target.open("rb") as image:
            if image.read(8) != b"\x89PNG\r\n\x1a\n":
                raise AssertionError("Invalid PNG signature")


class Documentation(unittest.TestCase):
    def test_markdown_examples(self):
        headings, links = scan(
            "## PDF / Notes\n"
            "```md\n## Example\n[demo](removed.md)\n```\n"
            "`[demo](gone.md)` [read](#pdf--notes) ![view](view.png)\n"
            "[site](https://example.com)\n"
            "## PDF / Notes\n"
        )
        self.assertEqual(headings, {"pdf--notes", "pdf--notes-1"})
        self.assertEqual(links, [(6, "#pdf--notes"), (6, "view.png")])

    def test_local_links(self):
        paths = [ROOT / "README.md", ROOT / "AGENTS.md", *DOCS.rglob("*.md")]
        pages = {path: scan(path.read_text(encoding="utf-8")) for path in paths}
        for path, (_, links) in pages.items():
            for line, ref in links:
                with self.subTest(file=path.relative_to(ROOT), line=line, ref=ref):
                    check_link(path, ref, pages)

    def test_performance_procedure_is_discoverable(self):
        for page in (ROOT / "AGENTS.md", DOCS / "performance-ja.md"):
            text = page.read_text(encoding="utf-8")
            for item in (
                "perf:manuscripts",
                "perf:standard",
                "perf:weekly",
                "PERF_RESULT",
                "baselines.json",
            ):
                with self.subTest(page=page, item=item):
                    self.assertIn(item, text)
        for page in (
            ROOT / "README.md",
            DOCS / "README.md",
            DOCS / "development-ja.md",
        ):
            self.assertIn("performance-ja.md", page.read_text(encoding="utf-8"))

    def test_first_citation(self):
        guide = (DOCS / "getting-started-ja.md").read_text(encoding="utf-8")
        example = DOCS / "examples"
        bib = (example / "forest.bib").read_text(encoding="utf-8")
        draft = (example / "forest.qmd").read_text(encoding="utf-8")
        self.assertRegex(bib.strip(), r"(?s)^@article\{Aoki2024,.*\n\}$")
        for field in ("author", "title", "journal", "year"):
            self.assertRegex(bib, rf"(?m)^\s*{field}\s*=\s*\{{[^{{}}]+\}}")
        prefix, header, body = draft.split("---\n", 2)
        self.assertEqual(prefix, "")
        self.assertIn("format: html", header.splitlines())
        self.assertIn("bibliography: references.json", header.splitlines())
        marker = "\u3010\u5f15\u7528\u3011"
        self.assertEqual(body.count(marker), 1)
        sentence = next(line for line in body.splitlines() if marker in line)
        # The BibTeX source key is local. Both tutorial manuscripts must
        # use the same canonical public ID issued by the library.
        sample = re.search(rf"\[\[cite:({PUBLIC_ID})--\u9752\u67282024\]\]", guide)
        self.assertIsNotNone(sample)
        self.assertIn(sentence.replace(marker, f"[@{sample[1]}]"), guide)

    def test_labeled_quarto_example(self):
        guide = (DOCS / "writing-ja.md").read_text(encoding="utf-8")
        examples = re.findall(r"```markdown\n(.*?)\n```", guide, flags=re.DOTALL)
        labeled = [example for example in examples if "scrinium.lua" in example]
        self.assertEqual(len(labeled), 1)
        _, header, body = labeled[0].split("---\n", 2)
        self.assertIn("bibliography: references.json", header.splitlines())
        self.assertIn("filters:\n  - scrinium.lua\n", header)
        sites = re.findall(rf"@\{{({PUBLIC_ID})--([^}}\s]+)\}}", body)
        self.assertEqual(len(sites), 2)
        self.assertEqual(sites[0][0], sites[1][0])
        self.assertNotEqual(sites[0][1], sites[1][1])


if __name__ == "__main__":
    unittest.main()
