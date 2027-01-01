"""Exercise the active Quarto project through the real library and clipboard."""

import json


def exercise_projects(desktop, ridge, forest):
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
            return desktop.clipboard() == ridge

        desktop.wait("plain key from the first row", selected)

    def expect_references(*keys):
        rows = json.loads(target.read_bytes())
        if [item["id"] for item in rows] != list(keys):
            raise AssertionError(f"Wrong project bibliography: {rows}")

    def notice():
        return min(desktop.pixels(114, 870, 116, 16)) < 150

    with desktop.start(path=desktop.db):
        first_row()
        toolbar = desktop.toolbar_background()
        desktop.key("ctrl+shift+n")
        desktop.wait(
            "project name and file inputs",
            lambda: min(desktop.pixels(514, 407, 222, 17)) < 100,
        )
        desktop.type("Review")
        desktop.key("Tab")
        desktop.copy(str(target))
        desktop.key("ctrl+a", "ctrl+v", "Return")
        desktop.wait("new project bibliography", target.is_file)
        # Disk publication precedes the UI result. Do not send search or copy
        # commands into a project dialog that is still closing.
        desktop.wait(
            "new project dialog dismissed",
            lambda: desktop.toolbar_background() == toolbar,
        )
        first_row()
        expect_references()  # Plain key copies must leave the project alone.

        def project_row():
            return min(desktop.pixels(16, 477, 32, 15)) < 100

        desktop.wait("writing project in sidebar", project_row)
        desktop.click(64, 452)
        desktop.wait("writing project folded", lambda: not project_row())
        desktop.click(64, 452)
        desktop.wait("writing project expanded", project_row)

        # Right-click an unselected row. Publish the clicked work, not the
        # selected one, and finish the file before exposing the clipboard.
        desktop.right_click(540, 297)
        desktop.wait("row menu", lambda: min(desktop.pixels(551, 402, 68, 10)) < 100)
        desktop.click(610, 434)
        desktop.wait("second citation", lambda: desktop.clipboard() == f"[@{forest}]")
        expect_references(forest)

    with desktop.start(path=desktop.db):
        first_row()
        desktop.key("shift+Down")
        for _ in range(2):
            desktop.copy("pending")
            desktop.key("ctrl+shift+c")
            desktop.wait(
                "group citation after restart",
                lambda: desktop.clipboard() == f"[@{ridge}; @{forest}]",
            )
            # Clipboard follows selection order. The project keeps each work
            # once in order of first publication, including after a restart.
            expect_references(forest, ridge)

        # The header exposes the same action without a modifier or menu.
        desktop.copy("pending")
        desktop.click(925, 31)
        desktop.wait(
            "project toolbar citation",
            lambda: desktop.clipboard() == f"[@{ridge}; @{forest}]",
        )
        expect_references(forest, ridge)

        exercise_scan(desktop, target, ridge, forest)
        desktop.key("ctrl+f", "Down")

        # Wait for a fresh status message, so a still-in-flight copy cannot
        # pass just because the clipboard and file have not changed yet.
        desktop.key("Home")
        desktop.wait("clear previous status", lambda: not notice())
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
        desktop.wait(
            "copy without project", lambda: desktop.clipboard() == f"[@{ridge}]"
        )
        if target.read_bytes() != manual:
            raise AssertionError("Copy with no project changed a bibliography")

    if article.read_bytes() != draft:
        raise AssertionError("Copy changed the Quarto manuscript")
    print("Quarto project, restart, repeat copies, external edit and opt-out passed")
    existing_project(desktop, ridge)


def existing_project(desktop, ridge):
    """Approve an existing BibTeX file, then append a managed record."""
    path = desktop.db.parent / "legacy.bib"
    original = b"% preserved\n@book{prior, title={Preserved}, custom={Keep me}}\n"
    path.write_bytes(original)
    with desktop.start(path=desktop.db):
        desktop.copy("pending")
        desktop.key("ctrl+f", "Down", "ctrl+c")
        desktop.wait("selected work", lambda: desktop.clipboard() == ridge)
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
        desktop.wait("appended citation", lambda: desktop.clipboard() == f"[@{ridge}]")
        content = path.read_bytes()
        if (
            not content.startswith(original)
            or content.count(b"{" + ridge.encode("ascii") + b",") != 1
        ):
            raise AssertionError(f"Unexpected bibliography: {content}")
    print("Existing BibTeX approval and append passed")


def word_project(desktop, kind="word"):
    """Copy into a manuscript project without authorizing external file writes."""
    import os
    from unittest.mock import patch

    from test_library_e2e import Desktop, register
    from test_odt_drafts import odt
    from test_word_drafts import write_draft

    folder = desktop.db.parent / f"{kind}-copy"
    folder.mkdir()
    if kind == "odt":
        target = folder / "paper.odt"
        target.write_bytes(odt())
    else:
        target = folder / "paper.docx"
        write_draft(target)
    original = target.read_bytes()
    config = folder / "settings"
    with patch.dict(os.environ, SCRINIUM_CONFIG_DIR=str(config)):
        word = Desktop(desktop.binary)
        word.db = folder / "library.sqlite3"

        def catalog():
            path = next((config / "projects").glob("*/*.json"), None)
            if not path:
                return {}
            return json.loads(path.read_bytes())

        def select():
            word.key("ctrl+f", "Down", "ctrl+c")
            return word.clipboard() == alpha

        with word.start():
            alpha = register(word, "alpha", "Alpha")
        labeled = alpha + "--Alpha"
        standard = f"[[cite:{labeled}]]"
        with word.start(path=word.db):
            word.copy("pending")
            word.wait("Word library ready", select)
            word.key("ctrl+shift+n")
            # Wait for each selected mode before typing.
            word.wait(
                "new project dialog",
                lambda: max(word.pixels(777, 334, 8, 2)) < 175,
            )
            word.click(1042, 344)
            word.wait(
                "Word manuscript mode",
                lambda: max(word.pixels(1013, 334, 8, 2)) < 175,
            )
            word.type("Draft")
            word.key("ctrl+a", "ctrl+c")
            word.wait("project name", lambda: word.clipboard() == "Draft")
            word.key("Tab")
            # Wait for the path input's blue focus ring, then for the detected
            # DOCX or ODT badge before asking the application to enroll it.
            word.wait(
                "manuscript path focus",
                lambda: min(word.pixels(550, 430, 50, 9)[::3]) < 128,
            )
            word.copy(str(target))
            word.key("ctrl+a", "ctrl+v")
            word.wait(
                f"{kind} path recognized",
                lambda: min(word.pixels(1030, 405, 58, 20)) < 100,
            )
            word.key("Return")
            word.wait(
                f"{kind} project activation", lambda: catalog().get("active") == "Draft"
            )
            # Persistence finishes before GPUI dismisses the dialog.
            word.wait(
                "manuscript dialog closed",
                lambda: min(word.pixels(1013, 334, 8, 2)) > 175,
            )
            if catalog()["projects"][0].get("syntax") != "standard":
                raise AssertionError("Manuscripts must default to Scrinium markers")
            if catalog()["projects"][0]["path"] != str(target):
                raise AssertionError("Unexpected Word manuscript path")
            if target.read_bytes() != original:
                raise AssertionError("Registration changed the manuscript")

        with word.start(path=word.db):
            word.copy("pending")

            word.wait("Word project restart", select)
            word.key("ctrl+shift+c")
            word.wait("Word citation copy", lambda: word.clipboard() == standard)
            project = catalog()["projects"][0]
            if project["format"] != kind or project["keys"] != [alpha]:
                raise AssertionError("Clipboard copy skipped Word project registration")
            if target.read_bytes() != original:
                raise AssertionError("Citation copy changed the manuscript")

            toolbar = word.toolbar_background()

            def edit_markers():
                word.click(775, 31)
                word.wait(
                    "notation menu item",
                    lambda: min(word.pixels(698, 149, 72, 14)) < 100,
                )
                word.click(750, 155)
                word.wait(
                    "standard notation selected",
                    lambda: max(word.pixels(613, 448, 8, 2)) < 175,
                )

            def select_pandoc():
                word.click(782, 457)
                word.wait(
                    "Pandoc selected",
                    lambda: max(word.pixels(745, 448, 8, 2)) < 175,
                )

            edit_markers()
            if kind == "word":
                # The button fades before the dialog releases pointer input.
                # Wait for the backdrop to clear and verify the actual copy.
                select_pandoc()
                word.key("Escape")
                word.wait(
                    "notation dialog dismissed",
                    lambda: word.toolbar_background() == toolbar,
                )
                word.copy("pending")
                word.key("ctrl+shift+c")  # Escape must return focus to the list.
                word.wait(
                    "unchanged notation after cancellation",
                    lambda: word.clipboard() == standard,
                )
                edit_markers()
                select_pandoc()
                word.click(967, 541)
                syntax, citation = "pandoc", "[@{" + labeled + "}]"
            else:
                word.click(875, 457)
                word.wait(
                    "custom delimiter inputs",
                    lambda: max(word.pixels(862, 428, 8, 2)) < 175,
                )
                # An invalid delimiter cannot be committed with Enter.
                word.copy("abc")
                word.key("ctrl+a", "ctrl+v", "Return")
                # X11 paste reads the clipboard asynchronously. Keep its owner
                # alive until the invalid marker replaces the sample with an error.
                word.wait(
                    "invalid delimiter warning",
                    lambda: word.error_visible(515, 496, 350, 30),
                )
                word.copy("pending")
                word.key("ctrl+a", "ctrl+c")
                word.wait(
                    "invalid delimiter retained", lambda: word.clipboard() == "abc"
                )
                if catalog()["projects"][0] != project:
                    raise AssertionError("Invalid notation changed the project")
                word.copy("{{ref:")
                word.key("ctrl+a", "ctrl+v", "Return")
                syntax = {"custom": {"open": "{{ref:", "close": "}}"}}
                citation = "{{ref:" + labeled + "}}"

            # Both fixtures contain three standard sites. Switching to Pandoc
            # additionally interprets the example comment as a site. Neither
            # change may be saved before the separate approval button appears.
            def approve_impact():
                if catalog()["projects"][0] != project:
                    raise AssertionError(
                        "Notation applied without reviewing changed sites"
                    )
                # Find the solid primary button below the scrollable change list.
                rgb = word.pixels(950, 592, 8, 84)
                rows = [
                    i for i in range(84) if max(rgb[i * 24 : (i + 1) * 24 : 3]) < 35
                ]
                if len(rows) < 6:
                    return False
                word.click(959, 592 + (rows[0] + rows[-1]) // 2)
                return True

            word.wait("approve notation impact", approve_impact)
            word.wait(
                "project notation saved",
                lambda: catalog()["projects"][0]["syntax"] == syntax,
            )
            # The save reaches disk before the modal releases the close action.
            word.wait(
                "notation review dismissed",
                lambda: word.toolbar_background() == toolbar,
            )

        with word.start(path=word.db):
            word.copy("pending")
            word.wait("edited project restart", select)
            word.key("ctrl+shift+c")
            word.wait("edited citation copy", lambda: word.clipboard() == citation)
            if target.read_bytes() != original or catalog()["projects"][0]["keys"] != [
                alpha
            ]:
                raise AssertionError(
                    "Changing notation modified the manuscript or keys"
                )
    print(
        f"{kind} manuscript project, notation change and read-only citation copy passed"
    )
