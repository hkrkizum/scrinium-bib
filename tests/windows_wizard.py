"""Exercise the actual NSIS pages up to, but never through, installation."""

import ctypes as c
import os
import subprocess
import time
from ctypes import wintypes as w
from pathlib import Path
from tempfile import TemporaryDirectory

from test_distribution import require

# NSIS Modern UI 2 dialog resources. The page and the outer dialog reuse IDs.
NEXT, BACK = 1, 3
LICENSE_TEXT, AGREEMENT, DIRECTORY = 1000, 1034, 1019
WM_GETTEXT, BM_GETCHECK, BM_CLICK = 0x000D, 0x00F0, 0x00F5
SMTO_ABORTIFHUNG = 2


def check_wizard(setup, default):
    # Give NSIS a private directory for plug-ins, including on early termination.
    with TemporaryDirectory() as temp:
        env = dict(os.environ, TEMP=temp, TMP=temp)
        with subprocess.Popen([setup], env=env) as process:
            try:
                _pages(process, default)
            finally:
                if process.poll() is None:
                    process.terminate()
                process.wait(timeout=10)
    print("Windows welcome, mandatory MIT agreement and default folder passed")


def _pages(process, default):
    user = c.WinDLL("user32", use_last_error=True)

    def bind(name, result, *args):
        call = getattr(user, name)
        call.restype = result
        call.argtypes = args
        return call

    callback = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    enumerate_windows = bind("EnumWindows", w.BOOL, callback, w.LPARAM)
    owner = bind("GetWindowThreadProcessId", w.DWORD, w.HWND, c.POINTER(w.DWORD))
    child = bind("GetDlgItem", w.HWND, w.HWND, c.c_int)
    find = bind("FindWindowExW", w.HWND, w.HWND, w.HWND, w.LPCWSTR, w.LPCWSTR)
    visible = bind("IsWindowVisible", w.BOOL, w.HWND)
    enabled = bind("IsWindowEnabled", w.BOOL, w.HWND)
    send = bind(
        "SendMessageTimeoutW",
        w.LPARAM,
        w.HWND,
        w.UINT,
        w.WPARAM,
        w.LPARAM,
        w.UINT,
        w.UINT,
        c.POINTER(c.c_size_t),
    )

    def owned(hwnd):
        pid = w.DWORD()
        return hwnd and owner(hwnd, c.byref(pid)) and pid.value == process.pid

    def message(hwnd, code, first=0, second=0):
        # Address only this setup process. Never focus a window or send keys.
        require(owned(hwnd), "Lost the installer control")
        result = c.c_size_t()
        if not send(hwnd, code, first, second, SMTO_ABORTIFHUNG, 3000, c.byref(result)):
            raise c.WinError(c.get_last_error())
        return result.value

    def text(hwnd):
        buffer = c.create_unicode_buffer(8192)
        message(hwnd, WM_GETTEXT, len(buffer), c.addressof(buffer))
        return buffer.value

    deadline = time.monotonic() + 60

    def wait(description, probe):
        while time.monotonic() < deadline:
            require(process.poll() is None, f"Installer exited during {description}")
            result = probe()
            if result:
                return result
            time.sleep(0.1)
        raise TimeoutError(f"Windows setup timed out during {description}")

    def welcome():
        dialogs = []

        @callback
        def collect(hwnd, _):
            if owned(hwnd) and visible(hwnd):
                dialogs.append(hwnd)
            return True

        enumerate_windows(collect, 0)
        for hwnd in dialogs:
            button, back = child(hwnd, NEXT), child(hwnd, BACK)
            if (
                button
                and enabled(button)
                and visible(button)
                and back
                and (not visible(back) or not enabled(back))
                and "Scrinium Bib" in text(hwnd)
            ):
                return hwnd

    dialog = wait("welcome", welcome)
    advance = child(dialog, NEXT)

    def control(item):
        page = find(dialog, None, "#32770", None)
        handle = child(page, item) if page else None
        return handle if handle and visible(handle) else None

    require(
        text(advance).replace("&", "").startswith(("Next", "\u6b21\u3078")),
        "Refusing to click an unexpected welcome button",
    )
    message(advance, BM_CLICK)
    box = wait("agreement checkbox", lambda: control(AGREEMENT))
    expected = (Path(__file__).resolve().parents[1] / "LICENSE").read_text("utf-8")
    displayed = text(control(LICENSE_TEXT))
    require(
        displayed.split() == expected.split(), "Wizard did not show the MIT license"
    )
    require(not message(box, BM_GETCHECK), "License agreement must start unchecked")
    require(not enabled(advance), "Next must be disabled before agreement")
    message(box, BM_CLICK)
    wait("license acceptance", lambda: message(box, BM_GETCHECK) and enabled(advance))
    message(advance, BM_CLICK)
    folder = wait("directory page", lambda: control(DIRECTORY))
    require(Path(text(folder)) == default, "Unexpected default install location")
    # The same button now starts installation. Do not click it again.
