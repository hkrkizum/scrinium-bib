"""Check the fixtures and summaries used to compare the two preview formats."""

import tempfile
import unittest
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile

import bench_word_screen as bench


class ScreenFixtures(unittest.TestCase):
    def test_formats_have_identical_text_and_explicit_page_breaks(self):
        with tempfile.TemporaryDirectory() as root:
            for revised in [False, True]:
                texts = []
                for suffix, part, marker in [
                    ("docx", "word/document.xml", "w:pageBreakBefore"),
                    ("odt", "content.xml", 'text:style-name="Next"'),
                ]:
                    path = Path(root) / f"fixture.{suffix}"
                    bench.sample(path, 10, revised)
                    with ZipFile(path) as archive:
                        xml = archive.read(part)
                    self.assertEqual(xml.count(marker.encode()), 9)
                    paragraphs = ET.fromstring(xml).findall(".//{*}p")
                    texts.append(
                        [
                            "".join(t.text or "" for t in p.findall(".//{*}t"))
                            if suffix == "docx"
                            else "".join(p.itertext())
                            for p in paragraphs
                        ]
                    )
                self.assertEqual(texts[0], texts[1])
                self.assertEqual(len(texts[0]), 4 + 1 + 9 + 60)
                self.assertEqual(texts[0][4].startswith("After save"), revised)

    def test_nearest_rank_uses_the_twenty_ninth_sample_out_of_thirty(self):
        self.assertEqual(bench.p95([1.0]), 1.0)
        self.assertEqual(bench.p95(list(range(30, 0, -1))), 29)


if __name__ == "__main__":
    unittest.main()
