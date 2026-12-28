"""Check startup, reconnect, ownership and action boundaries without Word."""

import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace as Obj
from unittest.mock import MagicMock, Mock, patch

from word_e2e import host
from word_e2e.preflight import PROGID


class WindowsSession(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name) / "trial.docx"
        self.trial = Obj(exe=self.path.with_name("scrinium-bib.exe"))
        self.doc = doc = MagicMock()
        self.app = app = MagicMock()
        doc.FullName = str(self.path)
        doc.ReadOnly = doc.TrackRevisions = False
        doc.ProtectionType = -1
        doc.Content.Text = "\r"
        doc.Windows.Item.return_value.Hwnd = 123
        doc.Paragraphs.Item.return_value.Range.End = 11
        app.Documents.Count = 0
        app.Windows.Count = 1
        app.ActiveWindow.Hwnd = 123
        app.ActiveDocument = doc

        def create(*args):
            app.Documents.Count = 1
            return doc

        def close(*args):
            app.Documents.Count = 0

        doc.Close.side_effect = close
        app.Documents.Add.side_effect = app.Documents.Open.side_effect = create
        app.COMAddIns.Item.return_value.Connect = False
        self.invoke = Mock()
        self.dispatch = Mock(return_value=app)
        self.proc = Mock()
        self.proc.pid = 1000
        self.proc.create_time.return_value = 1
        self.proc.name.return_value = "WINWORD.EXE"
        psutil = Obj(Process=Mock(return_value=self.proc))
        self.enterContext(
            patch.dict(
                sys.modules,
                {
                    "win32com.client": Obj(DispatchEx=self.dispatch),
                    "win32com": Mock(),
                    "psutil": psutil,
                    "win32process": Obj(
                        GetWindowThreadProcessId=Mock(return_value=(1, 1000))
                    ),
                },
            )
        )
        self.enterContext(patch("word_e2e.host.preflight", return_value=self.trial))
        self.modal = self.enterContext(patch("word_e2e.host.check_dialogs"))

    def launch(self, reopen=False):
        return host.launch(self.path, reopen, self.trial, self.invoke)

    def test_fresh_doc_uses_word_and_targets_only_the_known_ribbon(self):
        with self.launch() as word:
            self.dispatch.assert_called_once_with("Word.Application")
            self.app.COMAddIns.Item.assert_called_with(PROGID)
            self.assertTrue(self.app.COMAddIns.Item.return_value.Connect)
            self.assertEqual(word.info()["pid"], 1000)
            word.act("A", 1)
            self.doc.Range.assert_called_with(10, 10)
            self.doc.Range.return_value.Select.assert_called_once()
            self.invoke.assert_called_once_with(123, 1000, self.trial.exe, "A")
            word.save()
        self.doc.SaveAs2.assert_called_once_with(str(self.path), 12, False, "", False)
        self.doc.Save.assert_called_once()
        self.doc.Close.assert_called_once_with(0)
        self.app.Quit.assert_called_once_with(0)
        self.proc.wait.assert_called_once()
        self.assertIsNone(word.app)
        self.assertIsNone(word.doc)
        self.doc.Fields.Add.assert_not_called()
        self.doc.Fields.Update.assert_not_called()

    def test_signed_office_window_handle_is_compared_as_win32_handle(self):
        self.doc.Windows.Item.return_value.Hwnd = self.app.ActiveWindow.Hwnd = -2
        with self.launch() as word:
            word.act("B", 2)
            self.invoke.assert_called_once_with(4294967294, 1000, self.trial.exe, "B")

    def test_restart_only_reopens_document(self):
        self.path.touch()
        with self.launch(True):
            self.app.Documents.Open.assert_called_once_with(
                str(self.path), False, False, False
            )
        self.app.Documents.Add.assert_not_called()
        self.doc.SaveAs2.assert_not_called()
        self.doc.Save.assert_not_called()

    def test_refuses_wrong_starting_state_and_does_not_quit_an_existing_session(self):
        self.path.touch()
        with self.assertRaises(RuntimeError), self.launch():
            self.fail()
        self.dispatch.assert_not_called()
        self.app.Documents.Count = 1
        with self.assertRaises(RuntimeError), self.launch(True):
            self.fail()
        self.app.Documents.Open.assert_not_called()
        self.app.Quit.assert_not_called()

    def test_modal_or_document_switch_never_sends_a_second_command_or_quits(self):
        with self.assertRaises(RuntimeError), self.launch() as word:
            self.app.Documents.Count = 2
            word.act("update", 1)
        self.invoke.assert_not_called()
        self.app.Quit.assert_not_called()
        self.doc.Close.assert_not_called()

    def test_unknown_write_result_keeps_trial_available(self):
        self.invoke.side_effect = TimeoutError("unknown")
        with self.assertRaises(TimeoutError), self.launch() as word:
            word.act("A", 1)
        self.doc.Close.assert_not_called()
        self.app.Quit.assert_not_called()

    def test_save_as_leaves_the_window_alone(self):
        with self.assertRaises(RuntimeError), self.launch():
            self.doc.FullName = "other.docx"
        self.doc.Close.assert_not_called()
        self.app.Quit.assert_not_called()

    def test_policy_or_trial_change_stops_before_word_starts(self):
        with (
            patch("word_e2e.host.preflight", return_value=None),
            self.assertRaises(RuntimeError),
            self.launch(),
        ):
            self.fail()
        self.dispatch.assert_not_called()


if __name__ == "__main__":
    unittest.main()
