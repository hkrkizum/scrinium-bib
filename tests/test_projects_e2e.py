"""Exercise the active Quarto project through the real library and clipboard."""

import json


def exercise_projects(desktop):
    from test_project_scan_e2e import exercise_scan

    folder = desktop.db.parent / "review"
    folder.mkdir()
    target = folder / "references.json"
    article = folder / "main.qmd"
    draft = b"---\nbibliography: references.json\n---\n\nDraft\n"
    article.write_bytes(draft)

    def first_row():
        desktop.copy("pending")

        def selected():
            desktop.key("ctrl+f", "Down", "ctrl+c")
            return desktop.clipboard() == "ridge"

        desktop.wait("plain key from the first row", selected)

    def expect_references(*keys):
        rows = json.loads(target.read_bytes())
        if [item["id"] for item in rows] != list(keys):
            raise AssertionError(f"Wrong project bibliography: {rows}")

    def notice():
        return min(desktop.pixels(483, 95, 100, 16)) < 150

    with desktop.start(path=desktop.db):
        first_row()
        desktop.key("ctrl+shift+p")
        desktop.wait(
            "project name and file inputs",
            lambda: min(desktop.pixels(514, 407, 222, 17)) < 100,
        )
        desktop.type("Review")
        desktop.key("Tab")
        desktop.copy(str(target))
        desktop.key("ctrl+a", "ctrl+v", "Return")
        desktop.wait("new project bibliography", target.is_file)
        first_row()
        expect_references()  # Plain key copies must leave the project alone.

        # Right-click an unselected row. Publish the clicked work, not the
        # selected one, and finish the file before exposing the clipboard.
        desktop.right_click(540, 297)
        desktop.wait("row menu", lambda: min(desktop.pixels(551, 402, 68, 10)) < 100)
        desktop.click(610, 434)
        desktop.wait("second citation", lambda: desktop.clipboard() == "[@forest]")
        expect_references("forest")

    with desktop.start(path=desktop.db):
        first_row()
        desktop.key("shift+Down")
        for _ in range(2):
            desktop.copy("pending")
            desktop.key("ctrl+shift+c")
            desktop.wait(
                "group citation after restart",
                lambda: desktop.clipboard() == "[@ridge; @forest]",
            )
            # Clipboard follows selection order. The project keeps each work
            # once in order of first publication, including after a restart.
            expect_references("forest", "ridge")

        # The header exposes the same action without a modifier or menu.
        desktop.copy("pending")
        desktop.click(925, 31)
        desktop.wait(
            "project toolbar citation",
            lambda: desktop.clipboard() == "[@ridge; @forest]",
        )
        expect_references("forest", "ridge")

        exercise_scan(desktop, target)
        desktop.key("ctrl+f", "Down")

        # Wait for a fresh status message, so a still-in-flight copy cannot
        # pass just because the clipboard and file have not changed yet.
        desktop.key("Home")
        desktop.wait("clear list notice", lambda: not notice())
        manual = b'[{"id":"manual"}]'
        target.write_bytes(manual)
        desktop.copy("untouched")
        desktop.key("ctrl+shift+c")
        desktop.wait("external edit warning", notice)
        if desktop.clipboard() != "untouched" or target.read_bytes() != manual:
            raise AssertionError("Conflict changed the file or clipboard")

        # The same citation must still work after choosing copy-only mode.
        desktop.click(775, 31)
        desktop.wait("project menu", lambda: min(desktop.pixels(718, 58, 94, 12)) < 100)
        desktop.click(775, 66)
        first_row()
        desktop.key("ctrl+shift+c")
        desktop.wait("copy without project", lambda: desktop.clipboard() == "[@ridge]")
        if target.read_bytes() != manual:
            raise AssertionError("Copy with no project changed a bibliography")

    if article.read_bytes() != draft:
        raise AssertionError("Copy changed the Quarto manuscript")
    print("Quarto project, restart, repeat copies, external edit and opt-out passed")
    existing_project(desktop)


def existing_project(desktop):
    """Approve an existing BibTeX file, then append a managed record."""
    path = desktop.db.parent / "legacy.bib"
    original = b"% preserved\n@book{prior, title={Preserved}, custom={Keep me}}\n"
    path.write_bytes(original)
    with desktop.start(path=desktop.db):
        desktop.copy("pending")
        desktop.key("ctrl+f", "Down", "ctrl+c")
        desktop.wait("selected work", lambda: desktop.clipboard() == "ridge")
        desktop.key("ctrl+shift+o")
        desktop.wait(
            "existing bibliography dialog",
            lambda: min(desktop.pixels(514, 407, 222, 17)) < 100,
        )
        desktop.type("Legacy")
        desktop.key("Tab")
        desktop.copy(str(path))
        desktop.key("ctrl+a", "ctrl+v", "Return")
        desktop.wait(
            "existing bibliography preview",
            lambda: max(desktop.pixels(885, 624, 4, 5)) < 170,
        )
        if path.read_bytes() != original:
            raise AssertionError("Preview modified existing bibliography")
        desktop.click(926, 617)
        desktop.wait(
            "approval closes project dialog",
            lambda: min(desktop.pixels(514, 391, 222, 35)) > 175,
        )
        if path.read_bytes() != original:
            raise AssertionError("Registration modified existing bibliography")
        desktop.key("ctrl+f", "Down", "ctrl+shift+c")
        desktop.wait("appended citation", lambda: desktop.clipboard() == "[@ridge]")
        content = path.read_bytes()
        if not content.startswith(original) or content.count(b"{ridge,") != 1:
            raise AssertionError(f"Unexpected bibliography: {content}")
    print("Existing BibTeX approval and append passed")
