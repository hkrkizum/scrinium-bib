"""One ribbon command in a disposable UIA worker. Do not retry any input."""

import re
import sys
import time
from pathlib import Path

from .saved import TITLES

TIMEOUT = 10.0
PICKER = "Scrinium Bib - Word"
CITE = "\u5f15\u7528\u3092\u633f\u5165"
BUTTON = {
    "A": CITE,
    "B": CITE,
    "insert": "\u6587\u732e\u4e00\u89a7\u3092\u633f\u5165",
    "update": "\u6587\u732e\u4e00\u89a7\u3092\u66f4\u65b0\u30fb\u518d\u78ba\u8a8d",
}


class UiError(RuntimeError):
    """A diagnostic safe to return without document names or desktop text."""


def _windows():
    import win32gui

    handles = []
    win32gui.EnumWindows(lambda hwnd, _: handles.append(hwnd), None)
    return [h for h in handles if win32gui.IsWindowVisible(h)]


def _pid(hwnd):
    import win32process

    return win32process.GetWindowThreadProcessId(hwnd)[1]


def _diagnostic(hwnd):
    # Only retain a known Scrinium code and progress, never document names,
    # source descriptions, control values or other windows' contents.
    import win32gui

    labels = []

    def collect(child, _):
        if win32gui.GetClassName(child) == "Static":
            labels.append(win32gui.GetDlgItemText(hwnd, win32gui.GetDlgCtrlID(child)))

    try:
        win32gui.EnumChildWindows(hwnd, collect, None)
    except win32gui.error:
        return ""
    text = " ".join(labels)
    code = re.search(r"\[(W(?:0[1-9]|1[0-3]))\]", text)
    counts = re.search(r"\b([0-9]{1,3})\s*/\s*([0-9]{1,3})\s*$", text)
    return (f" {code[1]}" if code else "") + (
        f" {counts[1]}/{counts[2]}" if counts else ""
    )


def check_dialogs(pid: int) -> None:
    """There are no expected prompts, including W13, in the blank trial."""
    import win32gui

    for hwnd in _windows():
        if _pid(hwnd) != pid:
            continue
        if win32gui.GetWindowText(hwnd) == "Scrinium Word":
            raise UiError("Unexpected Scrinium Word dialog" + _diagnostic(hwnd))
        if win32gui.GetClassName(hwnd).startswith(("#32770", "bosa_sdm", "NUIDialog")):
            raise UiError("Unexpected Word dialog")


def _guard(hwnd, pid):
    import win32gui

    if (
        win32gui.GetForegroundWindow() != hwnd
        or _pid(hwnd) != pid
        or not win32gui.IsWindowVisible(hwnd)
        or not win32gui.IsWindowEnabled(hwnd)
    ):
        raise UiError("Target is not the active window")


def _wait(pid, stage, read):
    until = time.monotonic() + TIMEOUT
    while time.monotonic() < until:
        check_dialogs(pid)
        found = read()
        if found:
            return found
        time.sleep(0.1)
    raise UiError(f"Timed out waiting for {stage}")


def _one(controls, pid, title):
    matches = [
        item
        for item in controls
        if item.element_info.name == title and item.is_visible()
    ]
    if len(matches) > 1:
        raise UiError("Ambiguous UI control")
    if matches:
        control = matches[0]
        if control.element_info.process_id != pid:
            raise UiError("Unexpected UI process")
        if control.is_enabled():
            return control
    return None


def _picker(word, exe):
    import psutil
    import win32gui

    matches = [h for h in _windows() if win32gui.GetWindowText(h) == PICKER]
    if not matches:
        return None
    if len(matches) != 1:
        raise UiError("Ambiguous picker window")
    hwnd = matches[0]
    pid = _pid(hwnd)
    process = psutil.Process(pid)
    args = process.cmdline()
    if (
        process.ppid() != word
        or Path(process.exe()) != exe
        or len(args) != 3
        or args[1] != "--word-pick"
        or not re.fullmatch(f"{word:08x}" + "[0-9a-f]{32}", args[2])
        or not int(args[2][8:], 16)
    ):
        raise UiError("Unexpected picker origin")
    return hwnd, pid


def _choose(desktop, word, exe, name):
    import win32gui

    hwnd, pid = _wait(word, "picker launch", lambda: _picker(word, exe))
    root = desktop.window(handle=hwnd).wrapper_object()

    def ready(expected):
        buttons = root.descendants(control_type="Button")

        def by_title(title):
            return _one(buttons, pid, title)

        results = {key for key, title in TITLES.items() if by_title(title)}
        return by_title(CITE) if results == expected else None

    # Wait for both trial rows before filtering. GPUI's native WM_CHAR path
    # emits InputEvent::Change. Never send global keystrokes to the desktop.
    _wait(word, "initial picker results", lambda: ready(set(TITLES)))
    for letter in name:
        _guard(hwnd, pid)
        win32gui.PostMessage(hwnd, 0x102, ord(letter), 1)
    accept = _wait(word, "filtered picker result", lambda: ready({name}))
    if _picker(word, exe) != (hwnd, pid):
        raise UiError("The picker changed")
    _guard(hwnd, pid)
    accept.iface_invoke.Invoke()
    _wait(word, "picker closure", lambda: not win32gui.IsWindow(hwnd))
    return pid


def run_action(hwnd: int, pid: int, exe: Path, action: str) -> dict:
    """Invoke only the actual Scrinium ribbon. The STA verifies document effects."""
    if action not in BUTTON:
        raise UiError("Unknown Word action")
    # This process never handles a Word COM object. UI Automation needs MTA.
    sys.coinit_flags = 0
    stage = "setup"
    try:
        from pywinauto import Desktop

        desktop = Desktop(backend="uia")
        check_dialogs(pid)
        _guard(hwnd, pid)
        if _picker(pid, exe):
            raise UiError("A picker was already open")
        root = desktop.window(handle=hwnd).wrapper_object()

        def control(kind, title):
            return _one(root.descendants(control_type=kind, title=title), pid, title)

        stage = "Scrinium ribbon tab"
        tab = _wait(pid, stage, lambda: control("TabItem", "Scrinium"))
        _guard(hwnd, pid)
        tab.iface_selection_item.Select()
        stage = "Scrinium ribbon button"
        button = _wait(pid, stage, lambda: control("Button", BUTTON[action]))
        _guard(hwnd, pid)
        button.iface_invoke.Invoke()
        result = {"action": action}
        if action in ("A", "B"):
            stage = "picker"
            result["picker_pid"] = _choose(
                desktop, pid, exe, "Aster" if action == "A" else "Birch"
            )
        check_dialogs(pid)
        return result
    except Exception as error:
        if isinstance(error, UiError):
            raise
        # UIA, process and COM errors may include document text and paths.
        raise UiError(f"Word UI failed at {stage} ({type(error).__name__})") from None
