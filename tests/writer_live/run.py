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
from unittest.mock import patch
from uuid import uuid4
from zipfile import ZipFile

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

    def test_formatting_survives_save_and_preserves_neighboring_prose(self):
        doc = self.doc
        rich = [
            dict(runs("\U0001f9ea")[0], italic=True),
            dict(runs("\u5b57")[0], bold=True),
            dict(runs("1")[0], superscript=True),
            dict(runs("2")[0], subscript=True),
            *runs("x"),
        ]
        capture(doc).apply({A: rich}, FIRST)
        self.check_styles(doc)
        dest = self.root / "styled.odt"
        doc.storeToURL(dest.as_uri(), (option("FilterName", "writer8"),))
        copy = opened(self.desktop, dest.as_uri())
        self.addCleanup(copy.close, True)
        self.check_styles(copy)
        capture(doc).apply({A: runs("Plain")}, SECOND)
        cursor = doc.Text.createTextCursorByRange(doc.Text.Start)
        cursor.gotoEnd(True)
        self.assertEqual(cursor.CharWeight, 100)
        self.assertEqual(cursor.CharPosture.value, "NONE")
        self.assertEqual(cursor.CharEscapement, 0)

    def check_styles(self, doc):
        self.assertEqual(doc.Text.String, "Left \U0001f9ea\u5b5712x Right.")
        cursor = doc.Text.createTextCursorByRange(doc.Text.Start)
        cursor.goRight(4, False)
        normal = ("NONE", 100, 0)
        for expected in [
            normal,
            ("ITALIC", 100, 0),
            ("NONE", 150, 0),
            ("NONE", 100, 33),
            ("NONE", 100, -33),
            normal,
            normal,
        ]:
            self.assertTrue(cursor.goRight(1, True))
            self.assertEqual(
                (
                    cursor.CharPosture.value,
                    cursor.CharWeightAsian,
                    cursor.CharEscapement,
                ),
                expected,
            )
            cursor.collapseToEnd()

    def test_bad_formatting_never_changes_document(self):
        doc = self.doc
        snap = capture(doc)
        for invalid in [
            {"superscript": True, "subscript": True},
            {"italic": "yes"},
            {"text": "\x00"},
        ]:
            with self.assertRaises(ValueError):
                snap.apply({A: [dict(runs("bad")[0], **invalid)]}, FIRST)
            self.assertEqual(doc.Text.String, "Left  Right.")
            self.assertEqual(capture(doc).data, "")

    def test_failed_change_restores_anchors_and_property_in_one_step(self):
        doc = self.doc
        capture(doc).apply({A: runs("[1]")}, FIRST)
        snap = capture(doc)
        with (
            patch("document._format", side_effect=RuntimeError("format failure")),
            self.assertRaises(ValueError),
        ):
            snap.apply({A: runs("different")}, SECOND)
        move(doc, 0)
        self.assertEqual(doc.Text.String, snap.body)
        self.assertEqual(capture(doc).texts, snap.texts)
        self.assertEqual(capture(doc).data, FIRST)
        self.assertFalse(doc.UndoManager.isRedoPossible())
        self.assertFalse(doc.hasControllersLocked())

    def test_reject_nested_marks_and_changed_formatting(self):
        doc = self.doc
        capture(doc).apply({A: runs("[123]")}, FIRST)
        snap = capture(doc)
        cursor = doc.Text.createTextCursorByRange(doc.Text.Start)
        cursor.goRight(6, False)
        cursor.goRight(2, True)
        cursor.CharWeight = 150.0
        with self.assertRaises(ValueError):
            snap.apply({A: runs("[2]")}, SECOND)
        mark = doc.createInstance("com.sun.star.text.ReferenceMark")
        mark.Name = B
        doc.Text.insertTextContent(cursor, mark, True)
        with self.assertRaises(ValueError):
            capture(doc)

    def test_export_cleans_only_its_own_data_and_never_overwrites(self):
        doc = self.doc
        properties = doc.DocumentProperties.UserDefinedProperties
        properties.addProperty("Journal", 128, "External")
        state = '{"private":"article_key_1234"}'
        capture(doc).apply({A: [dict(runs("[1]")[0], bold=True)]}, state)
        move(doc, 15)
        capture(doc).apply(
            {A: [dict(runs("[1]")[0], bold=True)], BIB: runs("Aster\nBirch")}, state
        )
        snap = capture(doc)
        dest = self.root / "submission.odt"
        with self.assertRaises(ValueError):
            snap.export(str(dest.with_suffix(".txt")))
        self.assertFalse(dest.with_suffix(".txt").exists())
        snap.export(str(dest))
        self.assertEqual(snap.data, capture(doc).data)
        self.assertEqual(snap.texts, capture(doc).texts)
        self.assertEqual(snap.history, capture(doc).history)
        self.assertEqual(snap.url, doc.URL)
        self.assertTrue(doc.isModified())
        contents = dest.read_bytes()
        with self.assertRaises(ValueError):
            snap.export(str(dest))
        self.assertEqual(dest.read_bytes(), contents)
        with ZipFile(dest) as archive:
            self.assertEqual(archive.namelist()[0], "mimetype")
            for entry in archive.namelist():
                xml = archive.read(entry)
                for removed in (b"ScriniumBib", b"article_key_1234", b"scrinium-"):
                    self.assertNotIn(removed, xml)
        copy = opened(self.desktop, dest.as_uri())
        self.addCleanup(copy.close, True)
        self.assertEqual(copy.Text.String, snap.body)
        self.assertEqual(capture(copy).names, [])
        self.assertEqual(capture(copy).data, "")
        cursor = copy.Text.createTextCursorByRange(copy.Text.Start)
        cursor.goRight(5, False)
        cursor.goRight(3, True)
        self.assertEqual(cursor.CharWeight, 150)
        self.assertEqual(
            copy.DocumentProperties.UserDefinedProperties.getPropertyValue("Journal"),
            "External",
        )

    def test_export_refuses_stale_snapshot_and_destination_race(self):
        doc = self.doc
        capture(doc).apply({A: runs("[1]")}, FIRST)
        snap = capture(doc)
        dest = self.root / "race.odt"
        move(doc, 0)
        with self.assertRaises(ValueError):
            snap.export(str(dest))
        self.assertFalse(dest.exists())

        def competing_writer(source, target):
            self.assertEqual(list(Path(source).parent.iterdir()), [Path(source)])
            dest.write_bytes(b"Other file")
            os_link(source, target)

        os_link = os.link
        snap = capture(doc)
        with (
            patch("document.os.link", side_effect=competing_writer),
            self.assertRaises(ValueError),
        ):
            snap.export(str(dest))
        self.assertEqual(dest.read_bytes(), b"Other file")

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
