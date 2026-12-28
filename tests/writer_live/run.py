"""Drive the production document adapter against a dedicated LibreOffice process."""

import os
import signal
import subprocess
import sys
import time
import unittest
from contextlib import contextmanager
from pathlib import Path
from tempfile import TemporaryDirectory
from uuid import uuid4

import uno

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "office/writer"))
from document import capture


def option(name, value):
    item = uno.createUnoStruct("com.sun.star.beans.PropertyValue")
    item.Name = name
    item.Value = value
    return item


@contextmanager
def office(root):
    pipe = f"pipe,name=scrinium-{uuid4().hex};urp;StarOffice.ComponentContext"
    command = [
        os.environ.get("SCRINIUM_SOFFICE", "soffice"),
        "-env:UserInstallation=" + (root / "profile").as_uri(),
        "--headless",
        "--norestore",
        "--nodefault",
        "--nofirststartwizard",
        "--accept=" + pipe,
    ]
    local = uno.getComponentContext()
    resolver = local.ServiceManager.createInstanceWithContext(
        "com.sun.star.bridge.UnoUrlResolver", local
    )
    with subprocess.Popen(
        command,
        start_new_session=True,
        env={
            "HOME": str(root),
            "PATH": os.environ["PATH"],
            "LANG": "C.UTF-8",
            "DISPLAY": os.environ.get("DISPLAY", ""),
            "XAUTHORITY": os.environ.get("XAUTHORITY", ""),
        },
    ) as proc:
        try:
            for attempt in range(100):
                if proc.poll() is not None:
                    raise RuntimeError("Writer exited during startup")
                try:
                    remote = resolver.resolve("uno:" + pipe)
                    break
                except uno.getClass("com.sun.star.connection.NoConnectException"):
                    if attempt == 99:
                        raise
                    time.sleep(0.1)
            desktop = remote.ServiceManager.createInstanceWithContext(
                "com.sun.star.frame.Desktop", remote
            )
            yield desktop
            if not desktop.terminate() or proc.wait(timeout=8):
                raise RuntimeError("Writer shutdown failed")
        finally:
            if proc.poll() is None:
                os.killpg(proc.pid, signal.SIGKILL)


def opened(desktop, name="private:factory/swriter", readonly=False):
    options = (
        option("Hidden", True),
        option("ReadOnly", readonly),
        option(
            "MacroExecutionMode",
            uno.getConstantByName("com.sun.star.document.MacroExecMode.NEVER_EXECUTE"),
        ),
        option(
            "UpdateDocMode",
            uno.getConstantByName("com.sun.star.document.UpdateDocMode.NO_UPDATE"),
        ),
    )
    return desktop.loadComponentFromURL(name, "_blank", 0, options)


def move(doc, offset):
    view = doc.CurrentController.ViewCursor
    view.gotoStart(False)
    if offset and not view.goRight(offset, False):
        raise ValueError("Cannot position caret")


A, B, BIB = "scrinium-cite-1", "scrinium-cite-2", "scrinium-bibliography"
FIRST = '{"version":1}'
SECOND = '{"version":2}'


def runs(value):
    return [
        {
            "text": value,
            "bold": False,
            "italic": False,
            "superscript": False,
            "subscript": False,
        }
    ]


class LiveWriter(unittest.TestCase):
    def setUp(self):
        self.doc = opened(self.desktop)
        self.addCleanup(self.doc.close, True)
        self.doc.Text.String = "Left  Right."
        move(self.doc, 5)

    def test_edit_delete_undo_and_persistence(self):
        doc = self.doc
        capture(doc).apply({A: runs("[1]")}, FIRST)
        self.assertEqual(doc.Text.String, "Left [1] Right.")
        move(doc, 6)
        first = capture(doc)
        self.assertEqual(first.selection, A)
        self.assertEqual(first.texts, {A: "[1]"})
        move(doc, 15)
        second = capture(doc)
        self.assertEqual(second.index, 1)
        second.apply({A: runs("[1]"), B: runs("[2]")}, SECOND)
        self.assertEqual(doc.Text.String, "Left [1] Right.[2]")
        move(doc, 7)
        capture(doc).apply({A: runs("(A)"), B: runs("(B)")}, FIRST)
        self.assertEqual(doc.Text.String, "Left (A) Right.(B)")
        move(doc, 16)
        capture(doc).apply({A: runs("(A)")}, SECOND)
        self.assertEqual(doc.Text.String, "Left (A) Right.")
        doc.UndoManager.undo()
        move(doc, 0)
        self.assertEqual(doc.Text.String, "Left (A) Right.(B)")
        self.assertEqual(capture(doc).data, FIRST)
        self.assertEqual(capture(doc).names, [A, B])
        doc.UndoManager.redo()
        move(doc, 0)
        self.assertEqual(capture(doc).names, [A])
        self.assertEqual(capture(doc).data, SECOND)
        move(doc, 15)
        capture(doc).apply({A: runs("(A)"), BIB: runs("Aster\nBirch")}, FIRST)
        dest = self.root / "saved.odt"
        doc.storeAsURL(dest.as_uri(), (option("FilterName", "writer8"),))
        with TemporaryDirectory() as other, office(Path(other)) as second:
            reopened = opened(second, dest.as_uri(), True)
            try:
                with self.assertRaises(ValueError):
                    capture(reopened)
                self.assertEqual(reopened.Text.String, "Left (A) Right.Aster\nBirch")
            finally:
                reopened.close(True)
        copy = self.root / "copied.odt"
        copy.write_bytes(dest.read_bytes())
        opened_copy = opened(self.desktop, copy.as_uri())
        self.addCleanup(opened_copy.close, True)
        self.assertEqual(capture(opened_copy).data, FIRST)
        self.assertEqual(capture(opened_copy).texts, {A: "(A)", BIB: "Aster\nBirch"})

    def test_blank_document(self):
        doc = self.doc
        doc.Text.String = ""
        move(doc, 0)
        capture(doc).apply({A: runs("[1]")}, FIRST)
        capture(doc).apply({A: runs("[1]"), B: runs("[2]")}, SECOND)
        self.assertEqual(capture(doc).texts, {A: "[1]", B: "[2]"})

    def test_adjacent_insertion_undo_and_empty_state(self):
        doc = self.doc
        doc.Text.String = "\U0001f9ea"
        move(doc, 1)
        capture(doc).apply({A: runs("[1]")}, FIRST)
        self.assertEqual(capture(doc).caret, 4)
        doc.UndoManager.undo()
        move(doc, 0)
        self.assertEqual(capture(doc).data, "")
        self.assertEqual(capture(doc).names, [])
        doc.UndoManager.redo()
        move(doc, 4)
        capture(doc).apply({A: runs("[1]"), B: runs("[2]")}, SECOND)
        self.assertEqual(capture(doc).texts, {A: "[1]", B: "[2]"})
        move(doc, 5)
        capture(doc).apply({A: runs("[Longer]"), B: runs("[3]")}, FIRST)
        self.assertEqual(doc.Text.String, "\U0001f9ea[Longer][3]")
        move(doc, 0)
        capture(doc).apply({}, SECOND)
        self.assertEqual(doc.Text.String, "\U0001f9ea")
        self.assertEqual(capture(doc).data, SECOND)
        doc.UndoManager.undo()
        move(doc, 0)
        self.assertEqual(capture(doc).texts, {A: "[Longer]", B: "[3]"})

    def test_refuse_unsafe_writes(self):
        doc = self.doc
        snap = capture(doc)
        move(doc, 0)
        with self.assertRaises(ValueError):
            snap.apply({A: runs("[1]")}, FIRST)
        move(doc, 5)
        doc.Text.String = "Left  Right!"
        move(doc, 5)
        with self.assertRaises(ValueError):
            snap.apply({A: runs("[1]")}, FIRST)
        self.assertEqual(doc.Text.String, "Left  Right!")
        doc.RecordChanges = True
        with self.assertRaises(ValueError):
            capture(doc)
        doc.RecordChanges = False
        view = doc.CurrentController.ViewCursor
        view.goRight(1, True)
        with self.assertRaises(ValueError):
            capture(doc)
        view.collapseToStart()
        foreign = doc.createInstance("com.sun.star.text.ReferenceMark")
        foreign.Name = "foreign-citation"
        doc.Text.insertTextContent(doc.Text.Start, foreign, True)
        with self.assertRaises(ValueError):
            capture(doc)


if __name__ == "__main__":
    with TemporaryDirectory() as temp:
        LiveWriter.root = Path(temp)
        with office(LiveWriter.root) as desktop:
            LiveWriter.desktop = desktop
            result = unittest.main(verbosity=2, exit=False)
    if not result.result.wasSuccessful():
        raise SystemExit(1)
