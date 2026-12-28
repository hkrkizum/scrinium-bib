"""Exercise the Python extension and real debug binary in fresh Writer sessions."""

import os
import subprocess
import sys
import unittest
from contextlib import contextmanager
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import run
from bridge import Failure, call
from editor import BIB, CITE, Editor


@contextmanager
def document(root, path=None):
    with run.office(root) as desktop:
        doc = run.opened(desktop, path.as_uri()) if path else run.opened(desktop)
        try:
            yield doc
        finally:
            doc.close(True)


def edit(doc, label=None):
    if label:
        run.move(doc, doc.Text.String.index(label) + len(label))
    return Editor(run.capture(doc), call)


class Lifecycle(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(TemporaryDirectory()))
        self.db = self.root / "library.sqlite3"
        self.saved = self.root / "manuscript.odt"
        env = {
            "HOME": str(self.root),
            "PATH": os.environ["PATH"],
            "SCRINIUM_WRITER_BIN": str(self.binary),
            "SCRINIUM_WRITER_LIBRARY": str(self.db),
        }
        self.enterContext(patch.dict(os.environ, env))
        subprocess.run(
            [self.binary, "--writer-sample", self.db],
            env=env,
            check=True,
            timeout=30,
        )
        result = call({"op": "search", "query": ""})
        self.assertEqual(result["total"], 2)
        self.alpha, self.beta = sorted(result["works"], key=lambda w: w["key"])
        self.assertEqual((self.alpha["key"], self.beta["key"]), ("Alpha", "Beta"))
        verify = {
            "op": "verify",
            "token": result["token"],
            "works": result["works"],
            "library": "",
        }
        self.library = call(verify)["library"]
        self.assertTrue(self.library)
        with self.assertRaisesRegex(Failure, "changed"):
            call(dict(verify, works=[dict(self.alpha, title="Stale")]))

    def test_citation_lifecycle(self):
        with document(self.root) as doc:
            self.insert_and_refresh(doc)
            self.edit_and_delete(doc)
            self.format_group(doc)
            doc.storeAsURL(self.saved.as_uri(), (run.option("FilterName", "writer8"),))
            saved = run.capture(doc)
        self.db.rename(self.root / "offline.sqlite3")
        with self.assertRaisesRegex(Failure, "library"):
            call({"op": "search", "query": ""})
        original = self.saved.read_bytes()
        with document(self.root, self.saved) as doc:
            self.assert_preserved(doc, saved)
            edit(doc).refresh()
            self.assert_preserved(doc, saved)
            destination = self.root / "submission.odt"
            snap = run.capture(doc)
            snap.export(str(destination))
            self.assert_preserved(doc, saved)
            self.assertEqual(run.capture(doc).history, snap.history)
            self.assertEqual(doc.URL, self.saved.as_uri())
        self.assertEqual(self.saved.read_bytes(), original)
        self.assertFalse(self.db.exists())
        with document(self.root, destination) as copy:
            clean = run.capture(copy)
            self.assertEqual(clean.body, saved.body)
            self.assertEqual(clean.names, [])
            self.assertEqual(clean.data, "")

    def assert_preserved(self, doc, saved):
        snap = run.capture(doc)
        self.assertEqual(snap.names, saved.names)
        self.assertEqual(snap.texts, saved.texts)
        self.assertEqual(snap.body, saved.body)
        self.assertEqual(snap.data, saved.data)

    def insert_and_refresh(self, doc):
        doc.Text.String = "First \rSecond \rAgain \rGroup \rList "
        for label, work in (
            ("First ", self.alpha),
            ("Second ", self.beta),
            ("Again ", self.alpha),
        ):
            edit(doc, label).cite([(work, "")], self.library)
        edit(doc, "List ").bibliography()
        before = run.capture(doc)
        self.assertEqual(before.names, [CITE + "1", CITE + "2", CITE + "3", BIB])
        self.assertEqual(list(before.texts.values())[:3], ["(1)", "(2)", "(1)"])
        entries = before.texts[BIB].splitlines()
        self.assertEqual(len(entries), 2)
        self.assertIn("Alpha sample", entries[0])
        self.assertIn("Beta sample", entries[1])
        for _ in range(2):
            edit(doc).bibliography()
            self.assert_preserved(doc, before)

    def edit_and_delete(self, doc):
        second = edit(doc, "Second ")
        self.assertEqual(second.selected(), [(self.beta, "")])
        picks = [(self.beta, ""), (self.alpha, "")]
        second.cite(picks, self.library, edit=True)
        second = edit(doc, "Second ")
        self.assertEqual(second.selected(), picks)
        self.assertEqual(second.view.selection, CITE + "2")
        second.delete()
        snap = run.capture(doc)
        self.assertEqual(snap.names, [CITE + "1", CITE + "3", BIB])
        self.assertEqual(snap.texts[BIB].count("Alpha sample"), 1)
        self.assertNotIn("Beta sample", snap.data)
        self.assertIn("Second \nAgain (1)", snap.body)

    def format_group(self, doc):
        editor = edit(doc)
        editor.state["style"] = "ama"
        editor.refresh()
        citation = doc.ReferenceMarks.getByName(CITE + "1").Anchor
        self.assertEqual(citation.CharEscapement, 33)
        editor = edit(doc, "Group ")
        editor.state["style"] = "apa"
        picks = [(self.alpha, "17"), (self.beta, "38")]
        editor.cite(picks, self.library)
        editor = edit(doc, "Group ")
        snap = editor.view
        self.assertEqual(editor.selected(), picks)
        self.assertEqual(snap.names, [CITE + "1", CITE + "3", CITE + "4", BIB])
        for expected in ("2024a", "2024b", "17", "38"):
            self.assertIn(expected, snap.texts[CITE + "4"])
        for page in ("17", "38"):
            self.assertNotIn(page, snap.texts[CITE + "1"])
        self.assertEqual(len(snap.texts[BIB].splitlines()), 2)
        editor.state["style"] = "nlm"
        with self.assertRaisesRegex(Failure, "hidden-page"):
            editor.refresh()
        self.assert_preserved(doc, snap)
        self.assertEqual(run.capture(doc).history, snap.history)


if __name__ == "__main__":
    if len(sys.argv) != 2 or not Path(sys.argv[1]).is_absolute():
        raise SystemExit("Usage: lifecycle.py /absolute/path/to/debug/scrinium-bib")
    Lifecycle.binary = Path(sys.argv.pop())
    unittest.main(verbosity=2)
