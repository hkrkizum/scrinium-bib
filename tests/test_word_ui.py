"""Exercise the production UI driver against isolated Word and picker doubles."""

import re
import sys
import unittest
from contextlib import ExitStack
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch
from xml.etree import ElementTree

from word_e2e import ui
from word_e2e.saved import TITLES


def ribbon():
    source = Path(__file__).parents[1] / "crates/reference-word-ffi/src/probe.rs"
    xml = re.search(r"<customUI.*?</customUI>", source.read_text(), re.DOTALL)[0]
    return {
        item.get("onAction"): item.get("label")
        for item in ElementTree.fromstring(xml).iterfind(".//{*}button")
    }


EXE = Path("trial/scrinium-bib.exe")
LABELS = ribbon()


class Desktop:
    """Record UIA dispatches, model asynchronous search, and forbid global keys."""

    def __init__(self):
        self.foreground = 1
        self.windows = {1: (11, "OpusApp", "Word")}
        self.child = SimpleNamespace(
            ppid=lambda: 11,
            exe=lambda: str(EXE),
            cmdline=lambda: [str(EXE), "--word-pick", "0000000b" + "1" * 32],
        )
        self.actions = []
        self.query = ""
        self.filter = True
        self.duplicate = False
        self.modal = False
        self.stuck = False

    def invoke(self, hwnd, label):
        self.actions.append((hwnd, label))
        if self.modal:
            self.windows[3] = (11, "#32770", "Scrinium Word")
        elif hwnd == 1 and label == LABELS["ScriniumInsert"]:
            self.foreground = 2
            self.windows[2] = (22, "GPUI", "Scrinium Bib - Word")
        elif hwnd == 2 and not self.stuck:
            self.foreground = 1
            self.windows.pop(2)

    def window(self, *, handle):
        def descendants(*, control_type, title=None):
            if handle == 1:
                names = ["Scrinium"] if control_type == "TabItem" else LABELS.values()
            else:
                names = [LABELS["ScriniumInsert"]] + [
                    value
                    for name, value in TITLES.items()
                    if not self.filter or name == self.query or not self.query
                ]
            return [
                SimpleNamespace(
                    element_info=SimpleNamespace(
                        name=name, process_id=self.windows[handle][0]
                    ),
                    is_enabled=lambda: True,
                    is_visible=lambda: True,
                    iface_selection_item=SimpleNamespace(
                        Select=lambda: self.actions.append((1, "tab"))
                    ),
                    iface_invoke=SimpleNamespace(
                        Invoke=lambda name=name: self.invoke(handle, name)
                    ),
                )
                for name in names
            ] * (2 if self.duplicate else 1)

        return SimpleNamespace(
            wrapper_object=lambda: SimpleNamespace(descendants=descendants)
        )

    def post(self, hwnd, message, wparam, lparam):
        if (hwnd, message, self.foreground) != (2, 0x102, 2):
            raise AssertionError("Input escaped the expected picker")
        self.query += chr(wparam)

    def modules(self):
        return {
            "pywinauto": SimpleNamespace(Desktop=lambda backend: self),
            "psutil": SimpleNamespace(Process=lambda pid: self.child),
            "win32process": SimpleNamespace(
                GetWindowThreadProcessId=lambda hwnd: (7, self.windows[hwnd][0])
            ),
            "win32gui": SimpleNamespace(
                EnumChildWindows=lambda h, f, ctx: f(5, ctx),
                GetDlgCtrlID=lambda h: 65535,
                GetDlgItemText=lambda h, control: (
                    "Trial.docx [W09] test\nProgress 1 / 2"
                ),
                EnumWindows=lambda f, ctx: [f(h, ctx) for h in self.windows],
                GetForegroundWindow=lambda: self.foreground,
                GetClassName=lambda h: "Static" if h == 5 else self.windows[h][1],
                GetWindowText=lambda h: self.windows[h][2],
                IsWindowVisible=lambda h: h in self.windows,
                IsWindowEnabled=lambda h: h in self.windows,
                IsWindow=lambda h: h in self.windows,
                PostMessage=self.post,
            ),
        }


class WordUi(unittest.TestCase):
    def setUp(self):
        self.ui = Desktop()
        stack = ExitStack()
        self.addCleanup(stack.close)
        stack.enter_context(patch.dict(sys.modules, self.ui.modules()))
        stack.enter_context(patch.object(sys, "coinit_flags", 0, create=True))
        stack.enter_context(patch.object(ui, "TIMEOUT", 0.02))
        stack.enter_context(patch.object(ui.time, "sleep", return_value=None))

    def act(self, action):
        return ui.run_action(1, 11, EXE, action)

    def test_accept_matches_published_picker_label(self):
        path = (
            Path(__file__).parents[1]
            / "tools/gpui-probe/src/bin/library/word_picker/ja.tsv"
        )
        labels = dict(
            line.split("\t", 1)
            for line in path.read_text(encoding="utf-8").splitlines()
        )
        self.assertEqual(ui.CITE, labels["insert"])

    def test_focus_change_interrupts_query(self):
        def interrupt(*args):
            self.ui.post(*args)
            self.ui.foreground = 1

        with (
            patch.object(sys.modules["win32gui"], "PostMessage", interrupt),
            self.assertRaisesRegex(ui.UiError, "active window"),
        ):
            self.act("A")
        self.assertEqual(self.ui.query, "A")

    def test_search_and_confirm_once_per_citation(self):
        for name in ("Aster", "Birch", "Aster"):
            self.ui.actions.clear()
            self.ui.query = ""
            self.act(name[0])
            self.assertEqual(self.ui.query, name)
            insert = LABELS["ScriniumInsert"]
            self.assertEqual(self.ui.actions, [(1, "tab"), (1, insert), (2, insert)])

    def test_insert_and_both_refreshes_go_to_their_real_buttons(self):
        for action in ("insert", "update", "update"):
            self.act(action)
        self.assertEqual(
            [label for hwnd, label in self.ui.actions if label != "tab"],
            [LABELS["ScriniumBibliography"]] + [LABELS["ScriniumRefresh"]] * 2,
        )

    def test_wrong_window_or_ambiguous_tab_never_get_input(self):
        for invalid in ({"foreground": 8}, {"duplicate": True}):
            self.ui.__dict__.update(foreground=1, duplicate=False)
            self.ui.__dict__.update(invalid)
            with self.assertRaises(ui.UiError):
                self.act("A")
        self.assertEqual(self.ui.actions, [])

    def test_ignore_unrelated_modal_but_never_accept_word_dialog(self):
        self.ui.windows[4] = (22, "#32770", "Other")
        self.ui.modal = True
        with self.assertRaisesRegex(ui.UiError, "dialog"):
            self.act("update")
        self.assertEqual(self.ui.actions, [(1, "tab"), (1, LABELS["ScriniumRefresh"])])

    def test_redacts_dialog_text_and_reports_only_diagnostics(self):
        self.ui.windows[3] = (11, "#32770", "Scrinium Word")
        with self.assertRaisesRegex(ui.UiError, r"W09.*1/2") as failure:
            ui.check_dialogs(11)
        self.assertNotIn("Trial.docx", str(failure.exception))
        with (
            patch.object(
                sys.modules["win32gui"], "GetDlgItemText", return_value="private [W13]"
            ),
            self.assertRaisesRegex(ui.UiError, "W13"),
        ):
            ui.check_dialogs(11)
        self.assertEqual(self.ui.actions, [])

    def test_reject_wrong_owner_or_path_or_picker_protocol(self):
        for attribute, value in (
            ("ppid", 99),
            ("exe", "other.exe"),
            ("cmdline", ["preview"]),
        ):
            with (
                patch.object(self.ui.child, attribute, return_value=value),
                self.assertRaisesRegex(ui.UiError, "picker"),
            ):
                self.act("B")
            self.assertEqual(self.ui.query, "")
            self.ui.windows.pop(2)
            self.ui.foreground = 1

    def test_no_commit_before_results_change(self):
        self.ui.filter = False
        with self.assertRaisesRegex(ui.UiError, "result"):
            self.act("B")
        self.assertEqual(self.ui.actions, [(1, "tab"), (1, LABELS["ScriniumInsert"])])

    def test_no_replay_after_commit_timeout(self):
        self.ui.stuck = True
        with self.assertRaises(ui.UiError):
            self.act("A")
        self.assertEqual(len(self.ui.actions), 3)


if __name__ == "__main__":
    unittest.main()
