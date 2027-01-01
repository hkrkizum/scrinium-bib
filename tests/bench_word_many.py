"""Open five different managed DOCX comparisons in one real library process."""

import hashlib
import json
import os
import sys
from pathlib import Path
from time import sleep
from unittest.mock import patch

from bench_word_screen import memory_row
from performance.observation import Lifetime, Session
from test_library_e2e import Desktop, output, private_display, running
from test_word_documents import show_document, write_document


def check_session(windows, closed):
    if (
        len(windows) != 5
        or len({handle for handle, _ in windows}) != 5
        or len({label for _, label in windows}) != 5
        or closed["unreaped_children"]
        or closed["descendants"]
        or closed["live"]
        or closed["app_mib"] is None
    ):
        raise AssertionError("incomplete or leaked manuscript session")


def focus(desktop, target):
    for _ in range(6):
        before = desktop.window()
        if before == target:
            return
        desktop.key("alt+j")
        desktop.wait("next window", lambda before=before: desktop.window() != before)
    raise AssertionError("manuscript window disappeared")


def measure(desktop, trace):
    with desktop.start():
        library = desktop.window()
        monitor = Session(desktop.app)
        desktop.wait(
            "initial export check",
            lambda: trace.exists() and Lifetime.read(trace).exports > 0,
        )
        baseline = Lifetime.read(trace).live

        def observe():
            row = memory_row(monitor.sample())
            row["live"] = Lifetime.read(trace).live - baseline
            return row

        samples = [observe()]
        windows = []
        originals = {}
        for index in range(5):
            focus(desktop, library)
            path = Path.home() / f"study-{index}.docx"
            title = f"Study {index} atlas"
            write_document(path, titles=(title, "Rain atlas"))
            originals[path] = hashlib.sha256(path.read_bytes()).digest()
            show_document(desktop, library, path, title)
            windows.append((desktop.window(), title))
            samples.append(observe())

        # Confirm that all five distinct windows retained their own comparisons.
        for handle, title in reversed(windows):
            focus(desktop, handle)

            def copied(title=title):
                desktop.copy("empty")
                desktop.click(913, 267)
                desktop.key("ctrl+a", "ctrl+c")
                sleep(0.15)
                return title in desktop.clipboard()

            desktop.wait("matching manuscript", copied)
            desktop.key("Escape")
            desktop.wait(
                "closed manuscript", lambda handle=handle: desktop.window() != handle
            )
        desktop.wait("library only", lambda: desktop.window() == library)
        sleep(1)
        immediate = observe()
        sleep(4)
        closed = observe()
        check_session(windows, closed)
        if any(
            hashlib.sha256(path.read_bytes()).digest() != value
            for path, value in originals.items()
        ):
            raise AssertionError("source changed during preview")
        return {
            "case": "five-docx",
            "opened": samples,
            "after_1s": immediate,
            "after_5s": closed,
        }


def run(binary):
    desktop = Desktop(binary)
    trace = Path.home() / "lifetime.txt"
    with running("dwm"), patch.dict(os.environ, SCRINIUM_PERF_TRACE=str(trace)):
        desktop.wait(
            "window manager",
            lambda: (
                b"window id" in output("xprop", "-root", "_NET_SUPPORTING_WM_CHECK")
            ),
        )
        desktop.key("alt+m")
        print(json.dumps(measure(desktop, trace), allow_nan=False))


if __name__ == "__main__":
    app = Path(sys.argv[1]).resolve(strict=True)
    sys.exit(private_display(app, lambda: run(app)))
