"""Offline input validation for the isolated Scrinium sample generator."""

import hashlib
import tempfile
import unittest
from pathlib import Path

from run import checked_article, checked_target


class LibraryTests(unittest.TestCase):
    def test_requires_matching_credit_source_identity_and_pdf(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "pdf").mkdir()
            data = b"%PDF-1.7\nexample\n%%EOF"
            file = root / "pdf/PMC42.pdf"
            file.write_bytes(data)
            row = {
                "id": 1,
                "field": "exercise",
                "rank": 1,
                "pmcid": "PMC42",
                "doi": "10.0000/fixture",
                "pmid": "42",
                "authors": "Example A.",
                "title": "Fixture",
                "license": "CC BY",
                "source": "https://pmc-oa-opendata.s3.amazonaws.com/PMC42.1/PMC42.1.pdf",
                "path": "pdf/PMC42.pdf",
                "journal": "Fixture",
                "published": "2024-01-01",
                "bytes": len(data),
                "sha256": hashlib.sha256(data).hexdigest(),
                "page_count": 1,
                "keywords": '["trial"]',
                "mesh": "[]",
                "abstract": "Example",
            }
            credit = {
                **row,
                "license_url": "https://creativecommons.org/licenses/by/4.0/",
                "copyright": "",
                "notice": "Credit",
                "article": "https://doi.org/10.0000/fixture",
            }
            for key, new in [
                ("authors", ""),
                ("doi", "10.0000/other"),
                ("license_url", "https://example.org/"),
                ("sha256", "a" * 64),
                ("page_count", 4),
            ]:
                with self.assertRaises(ValueError):
                    checked_article(root, row, {**credit, key: new})
            self.assertEqual(checked_article(root, row, credit)["keywords"], ["trial"])
            file.write_bytes(data.replace(b"example", b"changed"))
            with self.assertRaises(ValueError):
                checked_article(root, row, credit)
            for name in ["../private.pdf", "pdf/PMC1.pdf"]:
                with self.assertRaises(ValueError):
                    checked_article(
                        root, {**row, "path": name}, {**credit, "path": name}
                    )

    def test_output_must_be_new_and_outside_corpus(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            root = base / "corpus"
            root.mkdir()
            for rejected in [root, root / "nested", base]:
                with self.assertRaises(ValueError):
                    checked_target(root, rejected)
            self.assertEqual(checked_target(root, base / "new"), base / "new")
            self.assertEqual(list(root.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
