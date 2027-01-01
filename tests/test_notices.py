"""Check the embedded notice generator with no network or Cargo dependencies."""

import json
import os
import sys
import unittest
import zlib
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "crates/scrinium-bib"))
import notices


class Notices(unittest.TestCase):
    def test_dependencies_below_local_service_crates_remain_in_notices(self):
        # Cargo metadata omits a source URL for every local crate in this chain.
        def package(name, local):
            return {
                "id": name,
                "name": name,
                "targets": [{"kind": ["lib"]}],
                "source": None if local else "registry+test",
            }

        def node(name, *children):
            return {
                "id": name,
                "deps": [
                    {"pkg": child, "dep_kinds": [{"kind": None}]} for child in children
                ],
            }

        graph = {
            "resolve": {
                "root": "scrinium-bib",
                "nodes": [
                    node("scrinium-bib", "reference-runtime"),
                    node(
                        "reference-runtime", "reference-inference", "reference-services"
                    ),
                    node("reference-services", "serde"),
                    node("reference-inference", "rten", "serde"),
                    node("serde"),
                    node("rten"),
                ],
            },
            "packages": [
                package("scrinium-bib", True),
                package("reference-runtime", True),
                package("reference-inference", True),
                package("reference-services", True),
                package("serde", False),
                package("rten", False),
            ],
        }
        self.assertCountEqual(
            [p["name"] for p in notices.dependencies(graph)], ["serde", "rten"]
        )

    def test_rten_family_embeds_upstream_mit_terms(self):
        for name in ("rten", "rten-onnx", "rten-tensor", "rten-gemm"):
            text = notices.supplemental(f"{name} 0.28.0")
            self.assertIn("Copyright (c) 2026 RTen project contributors.", text)
            self.assertIn("Permission is hereby granted", text)
            self.assertIn("96147920a58fd84057826dfd358a227c06d4447b", text)

    def test_wordcraft_embeds_workspace_terms_and_four_font_licenses(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            crate = root / "crates/fonts"
            crate.mkdir(parents=True)
            rev = "e059dd7ec2d5477a367195d7789ad085a39a8368"
            pkg = {
                "id": "wordcraft-fonts@0.22.0",
                "name": "wordcraft-fonts",
                "version": "0.22.0",
                "source": f"git+https://github.com/storytold/wordcraft?rev={rev}#{rev}",
                "manifest_path": str(crate / "Cargo.toml"),
                "targets": [{"kind": ["lib"]}],
                "license": "MIT OR Apache-2.0",
                "license_file": None,
            }
            graph = {
                "resolve": {
                    "root": pkg["id"],
                    "nodes": [{"id": pkg["id"], "deps": []}],
                },
                "packages": [pkg],
            }
            (root / "LICENSE-MIT").write_text("WordCraft MIT")
            (root / "LICENSE-APACHE").write_text("WordCraft Apache")
            (root / "NOTICE").write_text("WordCraft credits")
            fonts = root / "assets/fonts"
            fonts.mkdir(parents=True)
            for family in ["Inter", "SourceSans3", "SourceSerif4", "JetBrainsMono"]:
                (fonts / f"OFL-{family}.txt").write_text(f"Terms for {family}")
            entries = dict(notices.entries(graph))
            terms = entries["wordcraft-fonts 0.22.0 - MIT OR Apache-2.0"]
            self.assertIn("WordCraft MIT", terms)
            self.assertIn("WordCraft Apache", terms)
            self.assertEqual(entries["wordcraft - NOTICE"], "WordCraft credits")
            for family in [
                "Inter",
                "JetBrains Mono",
                "Source Sans 3",
                "Source Serif 4",
            ]:
                self.assertIn(f"wordcraft-fonts 0.22.0 - {family} - OFL-1.1", entries)
            for family in ["Inter", "SourceSans3", "SourceSerif4", "JetBrainsMono"]:
                self.assertIn(f"Terms for {family}", entries.values())
            (fonts / "OFL-Inter.txt").write_text(" ")
            with self.assertRaises(ValueError):
                list(notices.entries(graph))
            pkg["source"] = pkg["source"].replace(rev, "unreviewed")
            with self.assertRaises(ValueError):
                notices.crate_text(pkg)

    def test_craft_libraries_keep_own_notices_and_vendored_krilla_terms(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            rev = "c09cc994ba803972cbf7ae7f0c911035a6f43ce4"
            crate = root / "crates/image-codecs"
            crate.mkdir(parents=True)
            (root / "LICENSE-MIT").write_text("Craft MIT")
            (root / "LICENSE-APACHE").write_text("Craft Apache")
            (crate / "NOTICE").write_text("JPEG terms")
            pkg = {
                "name": "craft-image-codecs",
                "version": "0.1.0",
                "source": f"git+https://github.com/storytold/craft-libs?rev={rev}#{rev}",
                "manifest_path": str(crate / "Cargo.toml"),
                "license_file": None,
            }
            for text in ("Craft MIT", "Craft Apache", "JPEG terms"):
                self.assertIn(text, notices.crate_text(pkg))
            krilla = root / "vendor/krilla"
            krilla.mkdir(parents=True)
            pkg.update(
                name="krilla", version="0.8.2", manifest_path=str(krilla / "Cargo.toml")
            )
            terms = root / "licenses/pdf-writer"
            terms.mkdir(parents=True)
            (terms / "LICENSE_MIT").write_text("Krilla MIT")
            (terms / "LICENSE_APACHE").write_text("Krilla Apache")
            (terms / "LICENSE-ICC.txt").write_text("Clinton Ingram CC0")
            self.assertIn("Krilla MIT", notices.crate_text(pkg))
            self.assertNotIn("Craft MIT", notices.crate_text(pkg))
            self.assertIn(
                "Clinton Ingram CC0", dict(notices.asset_notices(pkg)).values()
            )

    def test_wordcraft_registry_dependencies_preserve_upstream_credits(self):
        self.assertIn(
            "0a81fd6928ea3b33c8cd484aa4575d50ffb98012",
            notices.supplemental("alloc-stdlib 0.3.0"),
        )
        wuff = notices.supplemental("wuff 0.2.10")
        for credit in [
            "WOFF2 Authors",
            "Nico Burns",
            "2014 Google Inc.",
            "2015 Google Inc.",
        ]:
            self.assertIn(credit, wuff)
        pkg = {"name": "hayro-jpeg2000", "version": "0.3.5"}
        self.assertIn(
            "Universite catholique de Louvain",
            dict(notices.port_notices(pkg))["hayro-jpeg2000 0.3.5 - OpenJPEG"],
        )

    def test_linux_dbus_license_is_included_from_registry(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "LICENSE").write_text("Upstream D-Bus MIT")
            pkg = {
                "id": "zbus@5.19.2",
                "name": "zbus",
                "version": "5.19.2",
                "source": "registry+https://github.com/rust-lang/crates.io-index",
                "manifest_path": str(root / "Cargo.toml"),
                "targets": [{"kind": ["lib"]}],
                "license": "MIT",
                "license_file": None,
            }
            graph = {
                "resolve": {
                    "root": pkg["id"],
                    "nodes": [{"id": pkg["id"], "deps": []}],
                },
                "packages": [pkg],
            }
            self.assertIn(
                "Upstream D-Bus MIT",
                dict(notices.entries(graph))["zbus 5.19.2 - MIT"],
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

    @patch.dict(os.environ, CARGO_CFG_TARGET_OS="windows")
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

    def test_linux_native_credits_follow_the_build_target_and_survive_encoding(self):
        expected = {
            "libxkbcommon 1.7.0 / libxkbcommon-x11": [
                "Daniel Stone",
                "Silicon Graphics",
                "Digital Equipment Corporation",
                "Joseph Adams",
                "Pierre Le Marre",
                "Red Hat, Inc.",
                "Oracle and/or its affiliates",
            ],
            "libxcb / libxcb-xkb": ["Bart Massey", "Jamey Sharp", "Josh Triplett"],
            "xcb-proto - xproto and xkb": ["Jamey Sharp", "Open Text Corporation"],
        }
        with patch.dict(os.environ, CARGO_CFG_TARGET_OS="linux"):
            data = notices.encode(notices.entries())
        linux = {row["title"]: row["text"] for row in json.loads(zlib.decompress(data))}
        with patch.dict(os.environ, CARGO_CFG_TARGET_OS="windows"):
            windows = dict(notices.entries())
        self.assertEqual(linux.keys() - windows.keys(), set(expected))
        for title, credits in expected.items():
            with self.subTest(title=title):
                for text in ["https://", "Permission", "WARRANTY", *credits]:
                    self.assertIn(text, linux[title])

    @patch.dict(os.environ, CARGO_CFG_TARGET_OS="linux")
    def test_linux_native_credits_are_required_even_without_cargo_dependencies(self):
        with TemporaryDirectory() as temp:
            folder = Path(temp)
            with patch.object(notices, "NATIVE_LICENSES", folder):
                with self.assertRaises(FileNotFoundError):
                    list(notices.entries())
                (folder / "libxkbcommon.txt").write_text(" ")
                with self.assertRaises(ValueError):
                    list(notices.entries())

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
