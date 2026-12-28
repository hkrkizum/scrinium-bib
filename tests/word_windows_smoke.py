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


def main():
    from win32com.client import DispatchEx
    from win32file import GetDriveType

    if not callable(DispatchEx) or not callable(GetDriveType):
        raise TypeError("Missing Windows automation APIs")
    if isolate(automation, (), print, 30) == os.getpid():
        raise RuntimeError("UI Automation must run separately from Office COM")
    print("Windows automation dependencies loaded without starting Word")


if __name__ == "__main__":
    main()
