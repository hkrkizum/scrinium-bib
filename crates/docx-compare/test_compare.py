"""Contract of the DOCX round-trip test, independent of the two engines."""

import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from compare import differences, fixture, scan


class Probe(unittest.TestCase):
    def test_detects_lost_bindings_despite_unchanged_display(self):
        with TemporaryDirectory() as folder:
            original = Path(folder) / "original.docx"
            rebuilt = Path(folder) / "rebuilt.docx"
            fixture(original)
            before = scan(original)
            self.assertEqual(len(before["markers"]), 2)
            self.assertEqual(len(before["images"]), 1)
            self.assertEqual(len(before["instructions"]), 5)
            with ZipFile(original) as src, ZipFile(rebuilt, "x") as dst:
                for part in src.namelist():
                    data = src.read(part)
                    dst.writestr(part, data.replace(b"b:Comments", b"b:Lost"))
            self.assertEqual(differences(before, scan(rebuilt)), ["markers"])
            self.assertEqual(differences(before, scan(original)), [])

    def test_detects_source_edits_when_number_of_bindings_is_unchanged(self):
        with TemporaryDirectory() as folder:
            original = Path(folder) / "original.docx"
            rebuilt = Path(folder) / "rebuilt.docx"
            fixture(original)
            before = scan(original)
            with ZipFile(original) as src, ZipFile(rebuilt, "x") as dst:
                for part in src.namelist():
                    dst.writestr(part, src.read(part).replace(b"Cloud atlas", b"Lost"))
            self.assertEqual(differences(before, scan(rebuilt)), ["titles"])
