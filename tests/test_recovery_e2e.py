"""Check full backup and restore through the library's native dialogs."""

import json
import sqlite3
from contextlib import closing


def records(path):
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        if db.execute("PRAGMA integrity_check").fetchall() != [("ok",)]:
            raise AssertionError(f"Integrity check failed: {path.name}")
        if db.execute("PRAGMA foreign_key_check").fetchall():
            raise AssertionError(f"Invalid foreign keys: {path.name}")
        return db.execute(
            "SELECT title, citation_key FROM works ORDER BY id"
        ).fetchall()


def exercise_recovery(desktop):
    expected = records(desktop.db)
    if not expected:
        raise AssertionError("Recovery needs saved references")
    snapshot = desktop.db.parent / "snapshot"
    restored = desktop.db.parent / "restored"
    restored.mkdir()
    recovered = restored / "library.sqlite3"

    def text_at(x, y, width, height):
        return len(set(desktop.pixels(x, y, width, height))) > 16

    def open_dialog(x, y, name, region):
        parent = desktop.window()
        desktop.click(x, y)
        desktop.wait(name, lambda: desktop.window() != parent and text_at(*region))
        return parent

    def close_dialog(parent):
        desktop.key("alt+shift+c")
        desktop.wait("parent window", lambda: desktop.window() == parent)

    def submit_enabled():
        # The right edge of the primary button is solid navy when enabled.
        return min(desktop.pixels(1568, 845, 5, 5)) < 40

    def enter_path(y, path):
        def entered():
            if not submit_enabled():
                return False
            desktop.click(300, y)
            desktop.copy(str(path))
            desktop.key("ctrl+a", "ctrl+v", "ctrl+a")
            # Read the field back, not the clipboard used for the paste.
            desktop.copy("pending")
            desktop.key("ctrl+c")
            return desktop.clipboard() == str(path)

        desktop.wait("backup wizard path input", entered)

    def rejected():
        # The progress message and final error occupy the same status line.
        rgb = desktop.pixels(20, 834, 225, 30)
        return any(red > blue + 75 for red, blue in zip(rgb[::3], rgb[2::3]))

    def confirm(preview_y, result):
        desktop.click(1530, 848)
        desktop.wait(
            "preflight summary",
            lambda: text_at(32, preview_y, 280, 65) and submit_enabled(),
        )
        if result.exists():
            raise AssertionError("Preflight wrote output without confirmation")
        desktop.click(1530, 848)
        # The file can appear while the progress message is still visible.
        # The wizard ignores close requests until it enables Submit again.
        desktop.wait(
            "completed backup or restore",
            lambda: (
                result.is_file()
                and text_at(20, 834, 225, 30)
                and submit_enabled()
                and not rejected()
            ),
        )

    with desktop.start(path=desktop.db):
        library = open_dialog(1492, 870, "attachment panel", (1360, 775, 215, 22))
        panel = open_dialog(1402, 785, "backup form", (24, 200, 124, 20))
        enter_path(208, snapshot)
        manifest = snapshot / "manifest.json"
        confirm(320, manifest)
        close_dialog(panel)
        summary = json.loads(manifest.read_text(encoding="utf-8"))["stats"]
        if (
            summary["automatic"]
            or summary["partial"]
            or summary["works"] != len(expected)
        ):
            raise AssertionError("Unexpected full backup contents")

        open_dialog(1512, 785, "restore form", (24, 200, 124, 20))
        enter_path(208, snapshot)
        enter_path(297, desktop.db.parent)
        desktop.click(1530, 848)
        desktop.wait("non-empty destination rejected", rejected)
        enter_path(297, restored)
        confirm(450, recovered)
        close_dialog(panel)
        close_dialog(library)

    if records(desktop.db) != expected or records(recovered) != expected:
        raise AssertionError("Source or recovered references differ from the original")
    with desktop.start(path=recovered):
        # Clear the clipboard so an old key cannot satisfy this assertion.
        desktop.copy("unselected")

        def copy_first_reference():
            desktop.click(540, 266)
            desktop.key("ctrl+c")
            return desktop.clipboard() == expected[0][1]

        desktop.wait("first citation key from recovered library", copy_first_reference)
    print("Full backup, restore and reopen passed")
