"""Own one visible Word process in the STA. Never add or update fields via COM."""

import gc
import time
from contextlib import contextmanager
from pathlib import Path
from xml.etree import ElementTree as ET

from .preflight import PROGID, preflight
from .saved import B, check_state, citation_tag
from .ui import check_dialogs


def _items(collection):
    for i in range(1, collection.Count + 1):
        yield collection.Item(i)


def observe(doc, expected, expect_list):
    sources, tags, bibliographies = {}, [], []
    for item in _items(doc.Bibliography.Sources):
        source = ET.fromstring(item.XML)
        tag = source.findtext(B + "Tag")
        if (
            source.tag != B + "Source"
            or not tag
            or tag.casefold() in {t.casefold() for t in sources}
        ):
            raise ValueError("Invalid document source")
        sources[tag] = source.findtext(B + "Title", "")
    for field in _items(doc.Fields):
        tag = citation_tag(field.Code.Text)
        if field.Locked or field.Type != (96 if tag else 97):
            raise ValueError("Unexpected field type or lock")
        result = field.Result.Text
        if tag is None:
            bibliographies.append(result)
        elif result.strip():
            tags.append(tag)
        else:
            raise ValueError("Empty citation result")
    return check_state(tags, sources, bibliographies, expected, expect_list)


def mark_refresh(doc):
    # Change a fragment of the *display only* in this disposable document.
    # A missed refresh click must not pass on the previous correct result.
    lists = [f for f in _items(doc.Fields) if f.Type == 97]
    if len(lists) != 1 or lists[0].Locked:
        raise RuntimeError("Expected one editable trial bibliography")
    result = lists[0].Result
    before = result.Text
    offset = before.lower().index("aster")
    start = result.Start + len(before[:offset].encode("utf-16-le")) // 2
    fragment = doc.Range(start, start + 5)
    if fragment.Text.lower() != "aster":
        raise RuntimeError("Cannot locate trial title in bibliography")
    fragment.Text = "QAOLD"
    if "QAOLD" not in lists[0].Result.Text:
        raise RuntimeError("Could not stage an observable refresh")


def settle(read, seconds):
    deadline = time.monotonic() + seconds
    previous = None
    while True:
        try:
            result = read()
        except Exception as error:
            # Only retry rejected reads, never writes or UI invocations.
            if (
                getattr(error, "hresult", None) not in (-2147418111, -2147417846)
                or time.monotonic() >= deadline
            ):
                raise
            result = None
        if result and result["status"] == "PASS" and result == previous:
            return result
        if time.monotonic() >= deadline:
            if result and result["status"] == "FAIL":
                return result
            raise TimeoutError("Word state did not stabilize")
        previous = result
        time.sleep(0.25)


def guard(app, doc, hwnd):
    if (
        app.Documents.Count != 1
        or app.Windows.Count != 1
        or (app.ActiveWindow.Hwnd & 0xFFFFFFFF) != hwnd
        or (doc.Windows.Item(1).Hwnd & 0xFFFFFFFF) != hwnd
        or app.ActiveDocument._oleobj_ != doc._oleobj_
    ):
        raise RuntimeError("Trial document or active window changed")


class Session:
    def __init__(self, app, doc, hwnd, process, exe, invoke, path):
        self.app = app
        self.doc = doc
        self.hwnd = hwnd
        self.process = process
        self.exe = exe
        self.invoke = invoke
        self.path = path

    def info(self):
        return {
            "pid": self.process.pid,
            "started": self.process.create_time(),
            "version": str(self.app.Version),
            "build": str(self.app.Build),
            "style": str(self.doc.Bibliography.BibliographyStyle),
        }

    def _verify(self):
        check_dialogs(self.process.pid)
        guard(self.app, self.doc, self.hwnd)
        if Path(self.doc.FullName) != self.path:
            raise RuntimeError("Unexpected Word document path")

    def read(self, expected, expect_list):
        def snapshot():
            self._verify()
            return observe(self.doc, expected, expect_list)

        return settle(snapshot, 8)

    def act(self, action, paragraph):
        self._verify()
        # A separate paragraph keeps the next insertion outside the prior SDT.
        at = (
            1
            if action == "update"
            else self.doc.Paragraphs.Item(paragraph).Range.End - 1
        )
        if action == "update":
            mark_refresh(self.doc)
        self.doc.Range(at, at).Select()
        self.app.Activate()
        self._verify()
        self.invoke(self.hwnd, self.process.pid, self.exe, action)

    def save(self):
        self._verify()
        self.doc.Save()
        self._verify()


@contextmanager
def launch(path, reopen, trial, invoke):
    """Create a private Word instance. Never attach to a running application."""
    import psutil
    import win32process
    from win32com.client import DispatchEx

    if path.exists() != reopen or preflight(trial.exe.parent) != trial:
        raise RuntimeError("Trial registration, processes or output changed")
    app = DispatchEx("Word.Application")
    if app.Documents.Count != 0:
        raise RuntimeError("Unexpected document at Word startup")
    app.Visible = True
    # Disable macros on programmatic opens in this instance.
    app.AutomationSecurity = 3
    if reopen:
        doc = app.Documents.Open(str(path), False, False, False)
    else:
        doc = app.Documents.Add()
    hwnd = doc.Windows.Item(1).Hwnd & 0xFFFFFFFF
    pid = win32process.GetWindowThreadProcessId(hwnd)[1]
    process = psutil.Process(pid)
    if process.name().lower() != "winword.exe":
        raise RuntimeError("Unexpected Word process")
    guard(app, doc, hwnd)
    word = Session(app, doc, hwnd, process, trial.exe, invoke, path)
    if doc.ReadOnly or doc.TrackRevisions or doc.ProtectionType != -1:
        raise RuntimeError("Trial document is protected or tracking changes")
    app.Activate()
    app.WindowState = 1  # wdWindowStateMaximize
    addin = app.COMAddIns.Item(PROGID)
    if not addin.Connect:
        addin.Connect = True
    if not addin.Connect:
        raise RuntimeError("Scrinium add-in did not connect")
    if not reopen:
        if doc.Content.Text != "\r" or path.exists():
            raise RuntimeError("Expected a new blank document")
        guard(app, doc, hwnd)
        doc.Range(
            0, 0
        ).Text = "First citation: \rSecond citation: \rRepeated citation: \r"
        # wdFormatXMLDocument, no password, do not add to recent files.
        doc.SaveAs2(str(path), 12, False, "", False)
    word._verify()
    yield word

    # Only close on success. Preserve a failed trial for inspection, and
    # never dismiss a dialog or close a changed/foreign document.
    word._verify()
    doc.Close(0)  # wdDoNotSaveChanges
    if app.Documents.Count:
        raise RuntimeError("Word opened another document during cleanup")
    app.Quit(0)
    word.app = word.doc = None
    del addin, doc, app
    gc.collect()
    process.wait(timeout=15)
