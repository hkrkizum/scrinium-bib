"""Check both Windows automation stacks without activating Word or any add-in."""

import os
import sys

from run_word_e2e import isolate
from word_e2e import ui


def automation(_record):
    sys.coinit_flags = 0
    import psutil
    from pywinauto import Desktop

    desktop = Desktop(backend="uia")
    if desktop.backend.name != "uia":
        raise RuntimeError("Expected Windows UI Automation")
    ui.check_dialogs(os.getpid())
    return psutil.Process().pid


def diagnostic():
    """Check the static label adapter against a hidden native test window."""
    import win32con
    import win32gui

    window = win32gui.CreateWindowEx(
        0, "Static", "Trial", win32con.WS_POPUP, 0, 0, 100, 100, 0, 0, 0, None
    )
    try:
        win32gui.CreateWindowEx(
            0,
            "Static",
            "Trial [W09] progress 1 / 2",
            win32con.WS_CHILD,
            0,
            0,
            80,
            20,
            window,
            10,
            0,
            None,
        )
        if ui._diagnostic(window) != " W09 1/2":
            raise RuntimeError("Unexpected Win32 trial diagnostic")
    finally:
        win32gui.DestroyWindow(window)


def main():
    from win32com.client import DispatchEx
    from win32file import GetDriveType

    if not callable(DispatchEx) or not callable(GetDriveType):
        raise TypeError("Missing Windows automation APIs")
    diagnostic()
    if isolate(automation, (), print, 30) == os.getpid():
        raise RuntimeError("UI Automation must run separately from Office COM")
    print("Windows automation dependencies loaded without starting Word")


if __name__ == "__main__":
    main()
