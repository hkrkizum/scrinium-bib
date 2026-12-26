"""Check the embedded notice generator with no network or Cargo dependencies."""

import json
import sys
import unittest
import zlib
from pathlib import Path
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools/gpui-probe"))
import notices


class Notices(unittest.TestCase):
    def test_pdfium_credits(self):
        data = notices.pinned()
        self.assertEqual(len(data), 19)
        self.assertIn("Benoit Blanchon", data["LICENSE"])
        self.assertIn("PDFium Authors", data["licenses/pdfium.txt"])
        self.assertIn("FreeType Project", data["licenses/freetype.txt"])
        self.assertIn("Independent JPEG Group", data["licenses/libjpeg_turbo.ijg"])

    def test_distribution_document(self):
        text = notices.document().decode()
        for name, body in notices.bundled():
            self.assertIn(body, text, name)
        self.assertIn(
            "This software is based in part on the work of the Independent JPEG Group.",
            text,
        )

    def test_compressed_credits_and_duplicates(self):
        data = [("sample", 'a\n"\\\u00a9')]
        self.assertEqual(
            json.loads(zlib.decompress(notices.encode(data)))[0]["text"], data[0][1]
        )
        with self.assertRaises(ValueError):
            notices.encode(data * 2)

    def test_licenses_and_notices(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            pkg = {
                "manifest_path": str(root / "Cargo.toml"),
                "name": "example",
                "version": "1",
                "license": "MIT",
                "license_file": None,
            }
            with self.assertRaises(ValueError):
                notices.crate_text(pkg)
            pkg.update(name="accesskit", version="0.24.1")
            self.assertIn("Chromium Authors", notices.crate_text(pkg))
            (root / "LICENSE").write_text("License")
            (root / "NOTICE.txt").write_text("Credits")
            self.assertEqual(notices.crate_text(pkg), "License\n\nCredits")


if __name__ == "__main__":
    unittest.main()
