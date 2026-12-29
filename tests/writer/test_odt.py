"""Verify the ODT readback oracle independently of LibreOffice or Java."""

import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from odt import inspect


def marked(name, content):
    return (
        f'<text:reference-mark-start text:name="{name}"/>'
        + content
        + f'<text:reference-mark-end text:name="{name}"/>'
    )


class SavedDocument(unittest.TestCase):
    def read(self, paragraphs):
        xml = f"""<office:document-content
            xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0">
            <office:body><office:text>{paragraphs}</office:text></office:body>
        </office:document-content>"""
        with TemporaryDirectory() as directory:
            path = Path(directory) / "written.odt"
            with ZipFile(path, "x") as doc:
                doc.writestr("content.xml", xml)
            return inspect(path)

    def test_repeated_work_preserves_distinct_sites_and_surrounding_text(self):
        first = marked("c1", "[<text:span>1</text:span>]")
        second = marked("c2", "[2]")
        third = marked("c3", "[1]")
        text, marks = self.read(
            f"<text:p>Before {first}, {second}.</text:p>"
            f"<text:p><text:span>{third}</text:span> After</text:p>"
        )
        self.assertEqual(text, "Before [1], [2].\n[1] After")
        self.assertEqual(
            list(marks.items()), [("c1", "[1]"), ("c2", "[2]"), ("c3", "[1]")]
        )

    def test_bibliography_soft_breaks_spaces_tabs_and_empty_paragraphs(self):
        content = (
            'A<text:s text:c="2"/>Atlas<text:line-break/>'
            "B<text:tab/><text:span>Rain<text:s/>atlas</text:span>"
        )
        text, marks = self.read(
            "<text:p/>" + "<text:p>" + marked("bib", content) + "</text:p><text:p/>"
        )
        self.assertEqual(text, "\nA  Atlas\nB\tRain atlas\n")
        self.assertEqual(marks, {"bib": "A  Atlas\nB\tRain atlas"})

    def test_invalid_or_ambiguous_ranges_fail(self):
        for content in (
            '<text:reference-mark-start text:name="x"/>no end',
            'no start<text:reference-mark-end text:name="x"/>',
            '<text:reference-mark-start text:name="x"/>a<text:reference-mark-end text:name="y"/>',
            '<text:reference-mark text:name="point"/>',
            marked("x", ""),
            marked("", "unnamed"),
            marked("x", "a") + marked("x", "a"),
            marked("x", marked("y", "nested")),
        ):
            with self.subTest(content=content), self.assertRaises(ValueError):
                self.read(f"<text:p>{content}</text:p>")


if __name__ == "__main__":
    unittest.main()
