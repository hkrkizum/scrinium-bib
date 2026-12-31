"""Check manuscript declarations, preflight and approved citation repair."""

import time


def open_panel(desktop, toolbar, y, region, description):
    from test_writing_e2e import wait_for_control

    # A closing sheet and its successor can both have text in this region.
    # Require a launch followed by two matching samples of the new control.
    retry_after = None

    def sample():
        nonlocal retry_after
        shade = desktop.toolbar_background()
        if shade != toolbar:
            if retry_after is not None:
                pixels = desktop.pixels(*region)
                if min(pixels) < 90:
                    return shade, pixels
            return None
        # Sampling the launcher takes a separate screenshot. Check the overlay
        # again before clicking so a delayed dialog never receives the retry.
        if (
            (retry_after is None or time.monotonic() >= retry_after)
            and min(desktop.pixels(1370, y - 7, 64, 14)) < 100
            and desktop.toolbar_background() == toolbar
        ):
            desktop.click(1390, y)
            retry_after = time.monotonic() + 1
        return None

    wait_for_control(desktop, description, sample)


def exercise_scan(desktop, bibliography, ridge, forest):
    folder = bibliography.parent
    before = bibliography.read_bytes()
    declaration = "---\nbibliography: references.json\n---\n"
    # Three spellings across two chapters must resolve to one public ID.
    ja = ridge + "--\u5c71\u7530-2026"
    latin = ridge + "--Yamada-2026"
    chapters = {
        folder / "chapter.qmd": (
            declaration + f"- A\n    - [@{{{ja}}}, p. 4]\n<!-- @hidden -->\n"
        ).encode("utf-8"),
        folder / "appendix.qmd": (
            declaration + f"[-@unlisted; @{{{latin}}}]\n@{ridge}\n"
        ).encode("ascii"),
        folder / "different.qmd": (
            f"---\nbibliography: other.json\n---\n[@{ridge}]\n"
        ).encode("ascii"),
    }
    for chapter, content in chapters.items():
        chapter.write_bytes(content)

    def warning_at(y):
        rgb = desktop.pixels(432, y - 7, 68, 15)
        # The path may occupy this area while scanning. Wait for the red
        # warning, not orange subpixel antialiasing on a filename.
        return any(red - green > 125 for red, green in zip(rgb[::3], rgb[1::3]))

    def scan(paths):
        open_panel(desktop, toolbar, 181, (435, 367, 120, 14), "chapter input")
        desktop.copy(paths)
        desktop.key("ctrl+a", "ctrl+v")
        desktop.wait(
            "comparison ready", lambda: min(desktop.pixels(1018, 508, 5, 10)) < 40
        )
        desktop.click(1050, 514)

    def copy_row(y, key):
        desktop.copy("pending")
        desktop.click(612, y)
        desktop.wait(f"cross-check row {y}", lambda: desktop.clipboard() == key)

    def dismiss():
        desktop.key("Escape")
        desktop.wait(
            "dialog dismissed", lambda: desktop.toolbar_background() == toolbar
        )

    # Paths resolve relative to the active project, not the library root.
    desktop.click(1440, 846)
    desktop.wait("project tab", lambda: min(desktop.pixels(1370, 174, 64, 14)) < 100)
    toolbar = desktop.toolbar_background()
    scan("chapter.qmd\nappendix.qmd")
    desktop.wait("unregistered key warning", lambda: warning_at(487))

    # Two matching declarations precede the key rows. Three citation
    # positions yield four occurrences plus a single bibliography-only key.
    for row, key in enumerate(["unlisted", forest, ridge, ridge, ridge]):
        copy_row(487 + row * 34, key)
    dismiss()

    # A different output path leaves the citation visible but the unused
    # bibliography entries cannot be determined. No forest row precedes ridge.
    scan("different.qmd")
    desktop.wait("bibliography mismatch", lambda: warning_at(432) and warning_at(398))
    copy_row(467, ridge)
    dismiss()

    open_panel(desktop, toolbar, 211, (440, 353, 80, 15), "repair candidates")
    desktop.click(482, 360)
    desktop.wait("lookup result", lambda: min(desktop.pixels(1098, 346, 64, 15)) < 90)
    desktop.click(500, 291)
    desktop.copy("pending")
    desktop.key("ctrl+a", "ctrl+c")
    desktop.wait("repair by selected key", lambda: desktop.clipboard() == forest)
    dismiss()

    if bibliography.read_bytes() != before or (folder / "other.json").exists():
        raise AssertionError("Cross-check or repair preview changed the bibliography")
    for chapter, content in chapters.items():
        if chapter.read_bytes() != content:
            raise AssertionError("Cross-check or repair preview changed a manuscript")
    print("Project declarations, key occurrences and read-only repair lookup passed")


def prepare_legacy_project(database, registry, target, public_id):
    """Simulate a pre-ID publication without changing any library identity."""
    import hashlib
    import json
    import sqlite3
    from contextlib import closing

    with closing(sqlite3.connect(database)) as db:
        try:
            db.execute("UPDATE citation_ids SET token=randomblob(16)")
        except sqlite3.IntegrityError as err:
            if err.sqlite_errorname != "SQLITE_CONSTRAINT_TRIGGER":
                raise
        else:
            raise AssertionError("SQLite accepted a citation ID change")

    catalog = json.loads(registry.read_bytes())
    project = catalog["projects"][0]
    data = target.read_bytes()
    token = public_id.encode("ascii")
    if project["keys"] != [public_id] or data.count(token) != 1:
        raise AssertionError("The original publication has an unexpected identity")
    legacy = data.replace(token, b"forest")
    project["keys"] = ["forest"]
    project["digest"] = hashlib.sha256(legacy).hexdigest()
    registry.write_text(json.dumps(catalog), encoding="utf-8")
    target.write_bytes(legacy)
    return legacy


def exercise_repair(parent):
    """Bind a pre-ID publication to a stable ID, then recheck on restart."""
    import json
    import os
    from unittest.mock import patch

    from test_library_e2e import Desktop, register

    folder = parent.db.parent / "repair"
    folder.mkdir()
    target = folder / "references.json"
    source = folder / "article.qmd"
    original = b"---\nbibliography: references.json\n---\n\n[@forest, p. 3]\n"
    source.write_bytes(original)
    config = folder / "settings"

    def bindings():
        file = next((config / "projects").glob("*/*.json"))
        return json.loads(file.read_bytes())["projects"][0].get("bindings", {})

    with patch.dict(os.environ, SCRINIUM_CONFIG_DIR=str(config)):
        desktop = Desktop(parent.binary)
        desktop.db = folder / "library.sqlite3"

        def text(x, y, width=62):
            return min(desktop.pixels(x, y - 6, width, 12)) < 90

        def select(key):
            desktop.copy("pending")

            def first():
                desktop.key("ctrl+f", "Down", "ctrl+c")
                return desktop.clipboard() == key

            desktop.wait("library key " + key, first)

        with desktop.start():
            cedar = register(desktop, "Original", "cedar")
        with desktop.start(path=desktop.db):
            select(cedar)
            toolbar = desktop.toolbar_background()
            desktop.key("ctrl+shift+n")
            desktop.wait("new project dialog", lambda: text(514, 414, 222))
            desktop.type("Repair")
            desktop.key("Tab")
            desktop.copy(str(target))
            desktop.key("ctrl+a", "ctrl+v", "Return")
            desktop.wait("new project file", target.is_file)
            desktop.wait(
                "project creation finished",
                lambda: desktop.toolbar_background() == toolbar,
            )
            select(cedar)
            desktop.key("ctrl+shift+c")
            desktop.wait(
                "publish original", lambda: desktop.clipboard() == f"[@{cedar}]"
            )

        registry = next((config / "projects").glob("*/*.json"))
        before = prepare_legacy_project(desktop.db, registry, target, cedar)

        with desktop.start(path=desktop.db):
            select(cedar)
            desktop.click(1440, 846)
            desktop.wait("project tab for repair", lambda: text(1360, 212))
            # Start in the submission dialog with a stale key. Only a
            # successful repair should come back to a completed check.
            desktop.click(1390, 244)
            desktop.wait(
                "preflight for repair", lambda: submission_primary(desktop, False)
            )
            desktop.click(660, submission_primary(desktop, False))
            desktop.wait("stale binding", lambda: text(440, 360))
            desktop.click(482, 360)
            desktop.wait("empty lookup", lambda: text(440, 676))
            desktop.click(500, 275)
            desktop.copy("cedar")
            desktop.key("ctrl+a", "ctrl+v")
            desktop.click(1145, 275)
            desktop.wait("replacement candidate", lambda: text(1098, 346, 64))
            desktop.click(1120, 346)
            desktop.wait("replacement decision", lambda: text(445, 386))
            desktop.click(464, 704)
            review_y = 800  # Above the attachment controls and status bar.
            desktop.wait("final review", lambda: text(1230, review_y))
            if bindings() or before != target.read_bytes():
                raise AssertionError("Preview applied a repair without approval")
            desktop.click(1250, review_y)
            desktop.wait("published alias", lambda: bindings() == {"forest": cedar})
            desktop.wait(
                "automatic recheck after approval",
                lambda: submission_primary(desktop, True),
            )
            desktop.key("Escape")

        with desktop.start(path=desktop.db):
            select(cedar)
            desktop.key("ctrl+shift+c")
            desktop.wait(
                "alias after approved repair",
                lambda: desktop.clipboard() == "[@forest]",
            )
            if target.read_bytes() != before or source.read_bytes() != original:
                raise AssertionError("Repair changed the source or duplicated a work")
            exercise_submission(desktop, target)
            desktop.wait("project tab after repair", lambda: text(1360, 181))
            desktop.click(1390, 181)
            desktop.wait("source recheck", lambda: text(435, 367, 120))
            desktop.copy("article.qmd")
            desktop.key("ctrl+a", "ctrl+v")
            desktop.wait(
                "scan enabled", lambda: min(desktop.pixels(1018, 508, 5, 10)) < 40
            )
            desktop.click(1050, 514)
            desktop.wait("rechecked citation", lambda: text(535, 453, 144))
            desktop.copy("pending")
            desktop.click(612, 453)
            desktop.wait("rechecked alias", lambda: desktop.clipboard() == "forest")
            desktop.key("Escape")
    print("Repair approval, restart, alias copy and manuscript recheck passed")


def submission_primary(desktop, short):
    # The summary's height depends on the platform font and scan result.
    # Find the primary outline in the dialog body. Its label changes from
    # the seven-character check command to a three-character retry command.
    width = 100
    data = desktop.pixels(517, 324, width, 334)
    navy = bytes((0, 70, 139))
    tint = bytes((229, 236, 243))
    borders = []
    for row in range(334):
        line = data[row * width * 3 : (row + 1) * width * 3]
        if not line.startswith(navy * 25) or line.startswith(navy * 69) == short:
            continue
        # Ignore the navy focus ring on a different, white button.
        if any(
            data.startswith(tint * 20, (row + offset) * width * 3) for offset in (-1, 1)
        ):
            borders.append(row)
    if len(borders) == 2 and 19 <= borders[1] - borders[0] <= 27:
        return 324 + sum(borders) // 2
    return None


def exercise_submission(desktop, target):
    """Open the active project from the palette, check and close without writing."""
    from test_library_e2e import xdo

    before = target.read_bytes()
    toolbar = desktop.toolbar_background()
    desktop.key("ctrl+shift+p")
    desktop.wait(
        "submission command palette",
        lambda: min(desktop.pixels(492, 226, 185, 22)) < 100,
    )
    desktop.type("submission")
    desktop.key("Return")
    desktop.wait("submission preflight", lambda: submission_primary(desktop, False))
    desktop.click(524, submission_primary(desktop, False))
    xdo("mousemove", "--window", desktop.window(), "300", "160")
    desktop.wait(
        "submission check completed", lambda: submission_primary(desktop, True)
    )
    # Enter the issue list from the completed check, then return to it.
    # The normal repair entry point closes to the project instead.
    desktop.click(614, submission_primary(desktop, True))
    # The outgoing summary also has text at x=506 on the lookup row.
    # Wait for both the loaded citation row and the return button, which
    # moves while the asynchronous scan is in progress.
    desktop.wait(
        "loaded repair row and recheck button",
        lambda: (
            min(desktop.pixels(440, 352, 48, 16)) < 100
            and min(desktop.pixels(577, 697, 18, 14)) < 100
        ),
    )
    desktop.click(585, 704)
    xdo("mousemove", "--window", desktop.window(), "300", "160")
    desktop.wait(
        "same submission checked again", lambda: submission_primary(desktop, True)
    )
    desktop.key("Escape")
    desktop.wait("preflight closed", lambda: desktop.toolbar_background() == toolbar)
    if target.read_bytes() != before:
        raise AssertionError("Checking a submission changed its bibliography")
    print("Active-project palette preflight and cancel passed")
