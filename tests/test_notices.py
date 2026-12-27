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
    def test_vendored_linux_dbus_license_is_included(self):
        root = notices.HERE.parents[1] / "third_party/zbus"
        pkg = {
            "id": "zbus@5.19.0",
            "name": "zbus",
            "version": "5.19.0",
            "source": None,
            "manifest_path": str(root / "Cargo.toml"),
            "targets": [{"kind": ["lib"]}],
            "license": "MIT",
            "license_file": None,
        }
        graph = {
            "resolve": {"root": pkg["id"], "nodes": [{"id": pkg["id"], "deps": []}]},
            "packages": [pkg],
        }
        self.assertEqual(
            dict(notices.entries(graph)).get("zbus 5.19.0 - MIT"),
            (root / "LICENSE").read_text(encoding="utf-8"),
        )

    def test_dll_adds_its_own_versions_without_repeating_shared_crates(self):
        def graph(version):
            pkg = {
                "id": "serde@" + version,
                "name": "serde",
                "version": version,
                "source": "registry",
                "targets": [{"kind": ["lib"]}],
            }
            return {
                "resolve": {
                    "root": pkg["id"],
                    "nodes": [{"id": pkg["id"], "deps": []}],
                },
                "packages": [pkg],
            }

        used = notices.combined(graph("1.0.230"), graph("1.0.228"), graph("1.0.230"))
        self.assertEqual(sorted(pkg["version"] for pkg in used), ["1.0.228", "1.0.230"])

    def test_mpl_source_is_available_offline_and_pinned_to_the_build(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "src").mkdir()
            pkg = {
                "name": "option-ext",
                "version": "0.2.0",
                "license": "MPL-2.0",
                "manifest_path": str(root / "Cargo.toml"),
                "license_file": None,
            }
            (root / "LICENSE.txt").write_text("MPL text")
            (root / "Cargo.toml.orig").write_text("original manifest")
            (root / "src/lib.rs").write_text("library code")
            with self.assertRaises((ValueError, FileNotFoundError)):
                notices.crate_text(pkg)
            (root / "src/impl.rs").write_text("implementation code")
            text = notices.crate_text(pkg)
            self.assertIn(
                "https://crates.io/api/v1/crates/option-ext/0.2.0/download", text
            )
            for item in [
                "MPL text",
                "original manifest",
                "library code",
                "implementation code",
            ]:
                self.assertIn(item, text)
            pkg["version"] = "0.2.1"
            with self.assertRaises(ValueError):
                notices.crate_text(pkg)

    def test_bundled_notices_are_independent_of_the_cargo_graph(self):
        root = Path(__file__).resolve().parents[1]
        self.assertEqual(
            dict(notices.bundled()),
            {
                "Scrinium Bib": (root / "LICENSE").read_text(encoding="utf-8"),
                "CSL - styles and locales": (
                    root / "crates/reference-citation/assets/NOTICE.txt"
                ).read_text(encoding="utf-8"),
            },
        )

    def test_hayro_assets_are_complete_and_searchable(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            pkg = {
                "name": "hayro-font",
                "version": "0.6.0",
                "manifest_path": str(root / "Cargo.toml"),
            }
            assets = root / "assets"
            assets.mkdir()
            (assets / "README.md").write_text("Font provenance")
            with self.assertRaises(FileNotFoundError):
                list(notices.asset_notices(pkg))
            license = assets / "LICENSE_FOXIT"
            license.write_text("Copyright with conditions")
            self.assertEqual(
                list(notices.asset_notices(pkg)),
                [
                    (
                        "hayro-font 0.6.0 - Foxit standard fonts",
                        "Font provenance\n\nCopyright with conditions",
                    )
                ],
            )
            license.write_text(" ")
            with self.assertRaises(ValueError):
                list(notices.asset_notices(pkg))

    def test_hayro_ports_keep_upstream_terms_and_require_version_review(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            pkg = {
                "manifest_path": str(root / "Cargo.toml"),
                "name": "hayro-syntax",
                "version": "0.10.0",
            }
            apache = "Apache License\nVersion 2.0\nEND OF TERMS AND CONDITIONS"
            (root / "LICENSE-APACHE").write_text(apache)
            ports = dict(notices.port_notices(pkg))
            pdfjs = ports["hayro-syntax 0.10.0 - PDF.js"]
            pdfbox = ports["hayro-syntax 0.10.0 - Apache PDFBox"]
            self.assertIn("Copyright 2012 Mozilla Foundation", pdfjs)
            self.assertIn("Copyright 2014 The Apache Software Foundation", pdfbox)
            self.assertIn("Copyright (c) 2002-2007, www.pdfbox.org", pdfbox)
            self.assertIn(apache, pdfjs)
            self.assertIn(apache, pdfbox)
            pkg.update(name="hayro-jpeg2000", version="0.6.0")
            jpeg = dict(notices.port_notices(pkg))["hayro-jpeg2000 0.6.0 - OpenJPEG"]
            self.assertIn("Universite catholique de Louvain", jpeg)
            self.assertIn("Redistributions in binary form", jpeg)
            self.assertIn("EVEN IF ADVISED OF THE", jpeg)
            self.assertNotIn(apache, jpeg)
            pkg["version"] = "0.7.0"
            with self.assertRaises(ValueError):
                list(notices.port_notices(pkg))

    def test_missing_registry_license_is_pinned_to_the_alloc_stdlib_source(self):
        with TemporaryDirectory() as temp:
            pkg = {
                "manifest_path": str(Path(temp) / "Cargo.toml"),
                "name": "alloc-stdlib",
                "version": "0.2.4",
                "license_file": None,
            }
            text = notices.crate_text(pkg)
            self.assertIn("Copyright (c) 2016 Dropbox, Inc.", text)
            self.assertIn("ae42d22078b98549e987d2f03d12df7b984fde47", text)
            pkg["version"] = "0.2.5"
            with self.assertRaises(ValueError):
                notices.crate_text(pkg)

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
