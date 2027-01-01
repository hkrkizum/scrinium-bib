"""Exercise the packaged Windows GUI and report memory from an isolated library."""

import ctypes as c
import json
import os
import sqlite3
import subprocess
import sys
import time
from contextlib import closing
from ctypes import wintypes as w
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory


def selected(pid, title, visible, expected_pid, name):
    return (
        visible
        and pid == expected_pid
        and title.startswith("Scrinium Bib - ")
        and title.endswith(name)
    )


def report(samples):
    if not samples:
        raise ValueError("No memory samples")
    return {
        "samples": len(samples),
        "median_working_set_mib": round(median(ws for ws, _ in samples), 1),
        "peak_sampled_commit_mib": round(max(commit for _, commit in samples), 1),
    }


def window(app, name):
    user = c.WinDLL("user32", use_last_error=True)
    callback = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    user.EnumWindows.argtypes = [callback, w.LPARAM]
    user.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
    user.IsWindowVisible.argtypes = [w.HWND]
    user.GetWindowTextW.argtypes = [w.HWND, w.LPWSTR, c.c_int]
    found = []

    @callback
    def visit(handle, _):
        pid = w.DWORD()
        user.GetWindowThreadProcessId(handle, c.byref(pid))
        if pid.value == app.pid and user.IsWindowVisible(handle):
            title = c.create_unicode_buffer(2048)
            user.GetWindowTextW(handle, title, len(title))
            if selected(pid.value, title.value, True, app.pid, name):
                found.append(handle)
                return False
        return True

    deadline = time.monotonic() + 45
    while time.monotonic() < deadline:
        if app.poll() is not None:
            raise AssertionError(f"GUI exited early: {app.returncode}")
        user.EnumWindows(visit, 0)
        if found:
            return found[0]
        time.sleep(0.1)
    raise AssertionError("Library window did not open")


class Counters(c.Structure):
    # PROCESS_MEMORY_COUNTERS_EX on x64. WorkingSetSize includes shared pages.
    _fields_ = [
        ("cb", w.DWORD),
        ("faults", w.DWORD),
        ("peak_ws", c.c_size_t),
        ("ws", c.c_size_t),
        ("pool_and_pagefile", c.c_size_t * 6),
        ("private_usage", c.c_size_t),
    ]


def sample(app, hwnd):
    kernel = c.WinDLL("kernel32", use_last_error=True)
    kernel.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
    kernel.OpenProcess.restype = w.HANDLE
    kernel.CloseHandle.argtypes = [w.HANDLE]
    measure = kernel.K32GetProcessMemoryInfo
    measure.argtypes = [w.HANDLE, c.POINTER(Counters), w.DWORD]
    user = c.WinDLL("user32", use_last_error=True)
    user.MoveWindow.argtypes = [w.HWND, c.c_int, c.c_int, c.c_int, c.c_int, w.BOOL]
    user.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
    handle = kernel.OpenProcess(0x0410, False, app.pid)
    if not handle:
        raise c.WinError(c.get_last_error())
    try:
        for phase, widths in [
            ("startup", [1100] * 5),
            ("resize", [980, 1150] * 8),
            ("idle", [None] * 10),
        ]:
            samples = []
            for width in widths:
                if width and not user.MoveWindow(hwnd, 0, 0, width, 720, True):
                    raise c.WinError(c.get_last_error())
                time.sleep(0.25)
                counters = Counters()
                counters.cb = c.sizeof(counters)
                if not measure(handle, c.byref(counters), counters.cb):
                    raise c.WinError(c.get_last_error())
                samples.append((counters.ws / 2**20, counters.private_usage / 2**20))
            metrics = report(samples)
            print(json.dumps({"phase": phase, **metrics}), flush=True)
            if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
                with open(summary, "a", encoding="utf-8") as out:
                    print(
                        f"- Windows {phase} ({len(samples)} samples) "
                        f"median working set {metrics['median_working_set_mib']} MiB, "
                        f"peak sampled private commit {metrics['peak_sampled_commit_mib']} MiB",
                        file=out,
                    )
        if not user.PostMessageW(hwnd, 0x0010, 0, 0):  # WM_CLOSE
            raise c.WinError(c.get_last_error())
        if app.wait(timeout=20) != 0:
            raise AssertionError("GUI did not close cleanly")
    finally:
        kernel.CloseHandle(handle)


def exercise(binary):
    with TemporaryDirectory() as home:
        db = Path(home) / "test.sqlite3"
        env = dict(os.environ, SCRINIUM_CONFIG_DIR=str(Path(home) / "config"))
        for args in ([db], ["--open-existing", db]):
            with subprocess.Popen([binary, *args], env=env, cwd=home) as app:
                try:
                    sample(app, window(app, db.name))
                finally:
                    if app.poll() is None:
                        app.kill()
            with closing(sqlite3.connect(db.as_uri() + "?mode=ro", uri=True)) as conn:
                if conn.execute("SELECT count(*) FROM works").fetchone() != (0,):
                    raise AssertionError("Unexpected fixture contents")
                if conn.execute("PRAGMA quick_check").fetchone() != ("ok",):
                    raise AssertionError("Invalid SQLite file")


if __name__ == "__main__":
    exercise(Path(sys.argv[1]).resolve(strict=True))
