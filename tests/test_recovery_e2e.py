"""Check full backup and restore through the library's native dialogs."""

import hashlib
import json
import sqlite3
import tomllib
from contextlib import closing
from pathlib import Path


def records(path):
    from test_library_e2e import citation_id

    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        if db.execute("PRAGMA integrity_check").fetchall() != [("ok",)]:
            raise AssertionError(f"Integrity check failed: {path.name}")
        if db.execute("PRAGMA foreign_key_check").fetchall():
            raise AssertionError(f"Invalid foreign keys: {path.name}")
        rows = db.execute(
            "SELECT w.title, w.citation_key, c.token FROM works w "
            "LEFT JOIN citation_ids c ON c.work_id = w.id ORDER BY w.id"
        )
        return [(title, key, citation_id(token)) for title, key, token in rows]


def open_backup(desktop):
    # Backups belong to the library. A selection or an attachment panel is
    # never required, including immediately after opening an empty database.
    library = desktop.window()
    desktop.click(428, 32)
    desktop.wait("backup from toolbar", lambda: desktop.window() != library)
    copy_location(desktop, 78, desktop.db)
    desktop.wait(
        "loaded backup history", lambda: min(desktop.pixels(182, 124, 90, 15)) < 100
    )
    return library


def copy_location(desktop, y, path):
    def copied():
        desktop.copy("pending")
        desktop.click(1535, y)
        return desktop.clipboard() == str(path)

    desktop.wait("copy backup location", copied)


def exercise_recovery(desktop):
    from test_views_e2e import reopen_view
    from test_writing_e2e import reopen

    # Seed a managed attachment on the first work. The second must still match
    # the saved view that filters out papers with attachments.
    pdf = b"%PDF-1.4\n%Scrinium fixture\n%%EOF\n"
    files = desktop.db.with_suffix(".sqlite3.files")
    files.mkdir(exist_ok=True)
    filename = "pdf-" + "a" * 24 + ".pdf"
    (files / filename).write_bytes(pdf)
    with closing(sqlite3.connect(desktop.db)) as db, db:
        db.execute(
            "INSERT INTO attachments(work_id,role,mode,name,path,sha256) "
            "SELECT min(id),'main','managed','paper.pdf',?,? FROM works",
            (filename, hashlib.sha256(pdf).hexdigest()),
        )
    expected = records(desktop.db)
    if not expected:
        raise AssertionError("Recovery needs saved references")
    snapshot = desktop.db.parent / "snapshot"
    restored = desktop.db.parent / "restored"
    restored.mkdir()
    recovered = restored / "library.sqlite3"

    def text_at(x, y, width, height):
        return len(set(desktop.pixels(x, y, width, height))) > 16

    def close_dialog(parent):
        desktop.key("Escape")
        desktop.wait("parent window", lambda: desktop.window() == parent)

    def submit_enabled():
        # The right edge of the primary button is solid navy when enabled.
        return min(desktop.pixels(1473, 816, 5, 5)) < 40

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
        rgb = desktop.pixels(20, 805, 225, 30)
        return any(red > blue + 75 for red, blue in zip(rgb[::3], rgb[2::3]))

    def preview(preview_y, result):
        desktop.click(1440, 819)
        desktop.wait(
            "preflight summary",
            lambda: text_at(32, preview_y, 280, 65) and submit_enabled(),
        )
        if result.exists():
            raise AssertionError("Preflight wrote output without confirmation")

    def confirm(preview_y, result):
        preview(preview_y, result)
        desktop.click(1440, 819)
        # The file can appear while the progress message is still visible.
        # The wizard ignores close requests until it enables Submit again.
        desktop.wait(
            "completed backup or restore",
            lambda: (
                result.is_file()
                and text_at(20, 805, 225, 30)
                and submit_enabled()
                and not rejected()
            ),
        )

    with desktop.start(path=desktop.db):
        library = open_backup(desktop)
        preview_only = desktop.db.parent / "cancelled-backup"
        enter_path(303, preview_only)
        preview(420, preview_only)
        close_dialog(library)
        if preview_only.exists():
            raise AssertionError("Escape must discard the backup preview")

        open_backup(desktop)
        enter_path(303, snapshot)
        manifest = snapshot / "manifest.json"
        confirm(420, manifest)
        copy_location(desktop, 134, snapshot)
        close_dialog(library)
        release = Path(__file__).resolve().parents[1] / "dist-workspace.toml"
        version = tomllib.loads(release.read_text(encoding="utf-8"))["package"][
            "version"
        ]
        catalog = (snapshot / "README.html").read_text(encoding="utf-8")
        if f"Scrinium Bib {version} " not in catalog.replace("\u3000", " "):
            raise AssertionError("Backup catalog does not identify this release")
        summary = json.loads(manifest.read_text(encoding="utf-8"))["stats"]
        if (
            summary["automatic"]
            or summary["partial"]
            or summary["works"] != len(expected)
        ):
            raise AssertionError("Unexpected full backup contents")

        open_backup(desktop)
        desktop.click(188, 34)  # Restore to a different directory
        enter_path(303, snapshot)
        enter_path(391, desktop.db.parent)
        desktop.click(1440, 819)
        desktop.wait("non-empty destination rejected", rejected)
        enter_path(391, restored)
        confirm(550, recovered)
        close_dialog(library)

    if records(desktop.db) != expected or records(recovered) != expected:
        raise AssertionError("Source or recovered references differ from the original")
    for path in [desktop.db, snapshot / "library.sqlite3", recovered]:
        with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
            marker = db.execute(
                "SELECT 1 FROM sqlite_schema WHERE name='scrinium_export_instance'"
            ).fetchone()
        if bool(marker) != (path == desktop.db):
            raise AssertionError("Export registration must stay in the live library")
    with desktop.start(path=recovered):
        # Clear the clipboard so an old key cannot satisfy this assertion.
        desktop.copy("unselected")

        def copy_first_reference():
            desktop.click(540, 266)
            desktop.key("ctrl+c")
            return desktop.clipboard() == expected[0][2]

        desktop.wait("first citation key from recovered library", copy_first_reference)
    original = desktop.db
    originals = [original, original.with_name("library.toml"), files]
    try:
        for path in originals:
            path.rename(path.with_suffix(".offline" + path.suffix))
        desktop.db = recovered
        with closing(sqlite3.connect(recovered)) as db:
            (attachment,) = db.execute("SELECT path FROM attachments").fetchone()
        if (restored / "library.sqlite3.files" / attachment).read_bytes() != pdf:
            raise AssertionError("Recovered PDF differs")
        with desktop.start(path=recovered):
            reopen_view(desktop, expected[0][2], expected[1][2])
        with desktop.start(path=recovered):
            reopen(desktop, expected[0][2])
        if (
            recovered.with_name("references.json").read_bytes()
            != original.with_name("references.json").read_bytes()
        ):
            raise AssertionError("Recovered bibliography differs")
    finally:
        desktop.db = original
        for path in originals:
            moved = path.with_suffix(".offline" + path.suffix)
            if moved.exists():
                moved.rename(path)
    print("Full backup, PDF, restored view and manuscript export passed")


def exercise_updates(desktop):
    # Restoring a library must never authorize writes to the previous machine's
    # destinations. Only the original library opted in.
    registry = list((desktop.config.parent / "exports").glob("*.json"))
    if len(registry) != 1:
        raise AssertionError("Restoration created an automatic export")
    data = desktop.db.with_name("references.json")
    restored = desktop.db.parent / "restored" / "references.json"
    before = restored.read_bytes()
    if data.read_bytes() != before:
        raise AssertionError("Unexpected changes before test")
    with closing(sqlite3.connect(desktop.db)) as db, db:
        db.execute("UPDATE works SET title='revised' WHERE citation_key='ridge'")
    with desktop.start(path=desktop.db):
        desktop.wait(
            "tracked paper refreshed on restart",
            lambda: json.loads(data.read_bytes())[0]["title"] == "revised",
        )
    if restored.read_bytes() != before:
        raise AssertionError("Updated an unregistered file")
    print("Tracked export updated only its registered file")
