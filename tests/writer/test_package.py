"""Check the installable Writer archive without requiring an office runtime."""

import subprocess
import sys
import tomllib
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from xml.etree import ElementTree
from zipfile import ZipFile

OFFICE = Path(__file__).resolve().parents[2] / "office"
IDENTIFIER = "org.scrinium.bib.writer"
NAME = "{http://openoffice.org/2001/registry}name"
LANG = "{http://www.w3.org/XML/1998/namespace}lang"


class ExtensionPackage(unittest.TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.path = Path(folder.name) / "ScriniumWriter.oxt"
        self.build()
        self.archive = ZipFile(self.path)
        self.addCleanup(self.archive.close)

    def build(self):
        subprocess.run(
            [sys.executable, "-B", OFFICE / "build.py", self.path], check=True
        )

    def xml(self, name):
        return ElementTree.fromstring(self.archive.read(name))

    def test_repeatable_self_contained_archive(self):
        files = {
            "entry.py",
            "Addons.xcu",
            "ProtocolHandler.xcu",
            "description.xml",
            "META-INF/manifest.xml",
            "LICENSE",
            "pythonpath/scrinium_writer/__init__.py",
        }
        files.update(
            "pythonpath/scrinium_writer/" + path.name
            for path in (OFFICE / "writer").glob("*.py")
        )
        self.assertCountEqual(self.archive.namelist(), files)
        self.assertEqual(
            self.archive.read("LICENSE"), (OFFICE.parent / "LICENSE").read_bytes()
        )
        self.archive.close()
        before = self.path.read_bytes()
        self.build()
        self.assertEqual(before, self.path.read_bytes())

    def test_matches_release_version(self):
        with (OFFICE.parent / "dist-workspace.toml").open("rb") as file:
            package = tomllib.load(file)["package"]
        version = self.xml("description.xml").find("{*}version")
        self.assertEqual(version.get("value"), package["version"])

    def test_registration(self):
        description = self.xml("description.xml")
        self.assertEqual(description.find("{*}identifier").get("value"), IDENTIFIER)
        entries = self.xml("META-INF/manifest.xml")
        manifest = "{http://openoffice.org/2001/manifest}"
        self.assertEqual(
            {
                node.get(manifest + "full-path"): node.get(manifest + "media-type")
                for node in entries
            },
            {
                "entry.py": "application/vnd.sun.star.uno-component;type=Python",
                "ProtocolHandler.xcu": "application/vnd.sun.star.configuration-data",
                "Addons.xcu": "application/vnd.sun.star.configuration-data",
            },
        )
        handler = self.xml("ProtocolHandler.xcu").find("node/node")
        self.assertEqual(handler.get(NAME), IDENTIFIER)
        self.assertEqual(handler.findtext("prop/value"), "vnd.scrinium:*")

    def test_writer_menu_and_toolbar(self):
        ui = self.xml("Addons.xcu").find("node")
        menu = ui.find(f"node[@{NAME}='OfficeMenuBar']/node/node")
        toolbar = ui.find(f"node[@{NAME}='OfficeToolBar']/node")
        for group, commands in (
            (menu, "insert edit delete bibliography refresh style project export"),
            (toolbar, "insert edit bibliography refresh"),
        ):
            urls = []
            for item in group.findall("node"):
                urls.append(item.findtext(f"prop[@{NAME}='URL']/value"))
                self.assertEqual(
                    item.findtext(f"prop[@{NAME}='Context']/value"),
                    "com.sun.star.text.TextDocument",
                )
                titles = item.findall(f"prop[@{NAME}='Title']/value")
                self.assertEqual(
                    {title.get(LANG) for title in titles if title.text}, {"en", "ja"}
                )
            self.assertEqual(
                urls, ["vnd.scrinium:" + name for name in commands.split()]
            )
