"""Check the dedicated picker on the isolated X server with synthetic records."""

import sqlite3
import subprocess
import time
from contextlib import closing
from pathlib import Path


def exercise_picker(desktop):
    from test_library_e2e import output

    before = desktop.db.read_bytes()
    with closing(sqlite3.connect(desktop.db.as_uri() + "?mode=ro", uri=True)) as db:
        ids = dict(
            db.execute("SELECT title, id FROM works WHERE title IN ('alpine','boreal')")
        )
    cases = (
        (("ridge",), "Return", str(ids["alpine"])),
        (("forest",), "Escape", "0"),
        (("ridge", "forest"), "Return", f"{ids['boreal']},{ids['alpine']}"),
        (("forest", "ridge"), "Escape", "0"),
    )
    for terms, key, expected in cases:
        with subprocess.Popen(
            [desktop.binary, "--word-picker-preview", desktop.db],
            stdout=subprocess.PIPE,
            cwd=Path.home(),
        ) as picker:
            try:
                desktop.app = picker
                desktop.wait(
                    "standalone Word picker",
                    lambda: output(
                        "xdotool",
                        "search",
                        "--onlyvisible",
                        "--name",
                        "^Scrinium Bib - Word$",
                        check=False,
                    ),
                )
                time.sleep(0.6)
                for word in terms:
                    desktop.key("ctrl+a")
                    desktop.type(word)
                    time.sleep(1)
                    if len(terms) > 1:
                        desktop.key("ctrl+Return")
                        time.sleep(0.2)
                if len(terms) > 1:
                    desktop.key("ctrl+shift+Up")
                    time.sleep(0.2)
                desktop.key(key)
                result, _ = picker.communicate(timeout=12)
                if (
                    picker.returncode != 0
                    or f"word-selection={expected}".encode() not in result.splitlines()
                ):
                    raise AssertionError(f"Wrong picker response for {terms} / {key}")
            finally:
                desktop.app = None
                if picker.poll() is None:
                    picker.terminate()
    if desktop.db.read_bytes() != before:
        raise AssertionError("The picker modified the library")
    print("Word single and ordered selection, cancellation and read-only access passed")
