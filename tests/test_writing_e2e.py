"""Persist a page locator, restart and publish the same paper for Quarto."""

import json
import tomllib


def dark(desktop, x, y, width, height):
    return min(desktop.pixels(x, y, width, height)) < 80


def preview_enabled(desktop):
    # Check the solid fill of the primary Copy button. While the background
    # renderer is working the locator may already show text but is disabled.
    return min(desktop.pixels(1351, 856, 8, 10)) < 40


def copied_page(desktop, page="145"):
    # A paint can precede focus transfer from the modal. Retry the read
    # without typing into the input or using the previous clipboard value.
    if not preview_enabled(desktop) or not dark(desktop, 1510, 97, 60, 24):
        return False
    desktop.click(1545, 109)
    desktop.key("ctrl+a", "ctrl+c")
    return desktop.clipboard() == page and preview_enabled(desktop)


def guard(desktop, main, *, native=False, escape=False):
    if escape:
        desktop.key("Escape")
    elif native:
        desktop.key("alt+shift+c")
    else:
        desktop.click(1568, 26)

    def confirmation():
        if desktop.window() == main:
            raise AssertionError("Closed without protecting an unsaved manuscript")
        return max(desktop.pixels(764, 492, 3, 6)) < 180

    desktop.wait("manuscript save, discard or stay", confirmation)


def wait_for_control(desktop, description, capture):
    # A single frame can still be part of the opening transition. Require
    # two matching samples of the enabled control before sending one click.
    previous = None

    def ready():
        nonlocal previous
        current = capture()
        stable = current is not None and current == previous
        previous = current
        return stable

    desktop.wait(description, ready)


def site_action(desktop, y):
    def option():
        return desktop.pixels(585, y - 5, 105, 10)

    # The style heading behind the menu may already contain dark text.
    before = option()

    def opened():
        row = option()
        if row != before and dark(desktop, 560, 135, 220, 15):
            return row
        return None

    desktop.click(606, 108)
    wait_for_control(desktop, "citation site menu", opened)
    desktop.click(642, y)


def manager(desktop, main):
    desktop.wait(
        "output style window",
        lambda: desktop.window() != main and dark(desktop, 94, 857, 54, 13),
    )
    desktop.wait("formatted preview", lambda: preview_enabled(desktop))


def save(desktop, ridge):
    path = desktop.db.with_name("library.toml")

    def entry():
        if not path.is_file():
            return None
        papers = tomllib.loads(path.read_text(encoding="utf-8")).get("papers", {})
        if "Article" in papers:
            return papers["Article"]["entries"][0]
        return None

    main = desktop.window()
    desktop.copy("waiting")
    desktop.wait("initial first row", lambda: dark(desktop, 500, 255, 42, 17))
    desktop.click(540, 265)
    desktop.key("ctrl+c")
    desktop.wait("initial selection", lambda: desktop.clipboard() == ridge)
    desktop.click(1260, 31)
    desktop.wait("output toolbar", lambda: dark(desktop, 1248, 166, 95, 20))
    desktop.click(1260, 171)
    manager(desktop, main)
    desktop.click(1540, 108)
    desktop.type("144")
    # The first dark pixel could be the caret or a partially typed locator.
    # Observe the complete value before opening the save dialog.
    desktop.wait("render after typing", lambda: copied_page(desktop, "144"))
    style = desktop.window()
    desktop.key("alt+j")
    desktop.wait("main window with open draft", lambda: desktop.window() == main)
    initial = desktop.pixels(355, 192, 125, 19)
    desktop.click(528, 233)
    desktop.wait(
        "sort behind draft", lambda: desktop.pixels(355, 192, 125, 19) != initial
    )
    desktop.click(528, 233)
    desktop.key("alt+j")
    desktop.wait("return to draft", lambda: desktop.window() == style)
    desktop.copy("waiting")
    desktop.wait("page after sorting", lambda: copied_page(desktop, "144"))
    # Escape in a focused locator must run the same dirty check as Close.
    # A second Escape belongs only to the confirmation above the manager.
    guard(desktop, main, escape=True)
    desktop.key("Escape")
    desktop.copy("waiting")
    desktop.wait("draft after Escape", lambda: copied_page(desktop, "144"))
    guard(desktop, main)
    desktop.click(1026, 498)  # Stay
    desktop.copy("waiting")
    desktop.wait("draft after cancel", lambda: copied_page(desktop, "144"))
    guard(desktop, main)
    desktop.click(808, 498)  # Save with an empty name must keep the prompt open.

    def rejected():
        rgb = desktop.pixels(535, 458, 355, 38)
        return any(red > blue + 75 for red, blue in zip(rgb[::3], rgb[2::3]))

    desktop.wait("empty name rejected", rejected)
    desktop.key("Escape")
    desktop.copy("waiting")
    desktop.wait("draft after failed save", lambda: copied_page(desktop, "144"))
    desktop.click(123, 863)
    desktop.wait("paper name", lambda: dark(desktop, 1085, 346, 60, 16))
    desktop.click(520, 355)
    desktop.type("Article")
    desktop.click(1110, 354)
    desktop.wait("persisted manuscript", entry)
    if entry()["page"] != "144" or entry()["key"] != ridge:
        raise AssertionError("Incorrect locator or key in the saved paper")

    # The editor can show the previous value while rebinding the new paper.
    # Confirm both the title and the active selection before replacing it.
    def saved_paper():
        if preview_enabled(desktop) and dark(desktop, 371, 68, 60, 15):
            return desktop.pixels(371, 68, 89, 15)
        return None

    wait_for_control(desktop, "saved paper header", saved_paper)
    desktop.copy("waiting")
    desktop.wait("dialog closed", lambda: copied_page(desktop, "144"))
    # copied_page leaves the entire locator selected. Keep that focus.
    desktop.key("ctrl+a", "1", "4", "5")
    desktop.wait("new locator", lambda: copied_page(desktop))
    guard(desktop, main, native=True)
    desktop.click(808, 497)  # Save, then close
    desktop.wait("saved and closed", lambda: desktop.window() == main)
    if entry()["page"] != "145":
        raise AssertionError("Native close lost the last page edit")


def reopen(desktop, ridge, *, track=False):
    desktop.copy("waiting")
    main = desktop.window()
    desktop.open_style_manager()
    manager(desktop, main)
    desktop.click(123, 863)
    desktop.wait("saved paper", lambda: dark(desktop, 1019, 378, 83, 19))
    desktop.click(1052, 387)
    desktop.wait("review paper", lambda: dark(desktop, 1024, 590, 62, 15))
    desktop.click(1054, 597)

    desktop.wait("page after restart", lambda: copied_page(desktop))

    site_action(desktop, 141)  # Repeat at a new citation site.
    desktop.wait(
        "second citation starts with an empty locator",
        lambda: preview_enabled(desktop) and not dark(desktop, 1520, 101, 60, 14),
    )
    desktop.click(1540, 108)
    desktop.type("177")
    desktop.wait("independent page", lambda: copied_page(desktop, "177"))

    def export_button():
        # Look for solid primary fill, including the hover color, above or
        # below the label. Text behind the dialog cannot satisfy this check.
        pixels = desktop.pixels(975, 581, 70, 20)
        if any(bytes.fromhex(color) * 45 in pixels for color in ("00468b", "003c78")):
            return pixels
        return None

    dest = desktop.db.with_name("references.json")
    desktop.click(1282, 863)
    wait_for_control(desktop, "CSL JSON review", export_button)
    desktop.click(508, 593)
    desktop.wait("Quarto citation", lambda: desktop.clipboard() == f"[@{ridge}]")
    if track:
        desktop.click(658, 594)  # Opt into following the saved manuscript.
    desktop.click(993, 594)
    desktop.wait("published bibliography", dest.is_file)
    if track:
        desktop.wait(
            "local export registration",
            lambda: list((desktop.config.parent / "exports").glob("*.json")),
        )
    expected = [{"id": ridge, "type": "article-journal", "title": "alpine"}]
    before = dest.read_bytes()
    if json.loads(before) != expected:
        raise AssertionError("Incorrect bibliography or leaked locator")

    desktop.wait(
        "closed export", lambda: preview_enabled(desktop) and export_button() is None
    )
    desktop.click(1282, 863)
    wait_for_control(desktop, "second export", export_button)
    desktop.click(993, 594)
    desktop.wait("existing file warning", lambda: dark(desktop, 456, 569, 200, 12))
    if dest.read_bytes() != before:
        raise AssertionError("Overwrote an existing bibliography")
    desktop.key("Escape")
    desktop.wait("return from export", lambda: copied_page(desktop, "177"))
    site_action(desktop, 225)  # Remove the second occurrence only.
    desktop.wait("original page", lambda: copied_page(desktop))
    desktop.click(1540, 108)
    desktop.key("ctrl+a")
    desktop.type("147")
    desktop.wait("unsaved edit", lambda: copied_page(desktop, "147"))
    guard(desktop, main)
    desktop.click(940, 497)  # Discard
    desktop.wait("discarded and closed", lambda: desktop.window() == main)
    config = tomllib.loads(
        desktop.db.with_name("library.toml").read_text(encoding="utf-8")
    )
    if config["papers"]["Article"]["entries"][0]["page"] != "145":
        raise AssertionError("Discard changed the saved manuscript")
    print("Manuscript, saved page and Quarto export passed")


def transfer_list(desktop, ridge):
    """Review a list with two sites and add its one work to a new project."""
    target = desktop.db.with_name(
        "citation-list-transfer-with-a-wrapped-bibliography-path.json"
    )
    library = desktop.db.with_name("library.toml")
    tracked = desktop.db.with_name("references.json")
    original = tomllib.loads(library.read_text(encoding="utf-8"))["papers"]
    output = tracked.read_bytes()
    main = desktop.window()
    desktop.wait("library ready", lambda: dark(desktop, 500, 255, 42, 17))
    toolbar = desktop.toolbar_background()
    desktop.key("ctrl+shift+n")
    desktop.wait("project inputs", lambda: dark(desktop, 514, 407, 222, 17))
    desktop.type("Transfer")
    desktop.key("Tab")
    desktop.copy(str(target))
    desktop.key("ctrl+a", "ctrl+v", "Return")
    desktop.wait("new empty project file", target.is_file)
    desktop.wait(
        "transfer project dialog dismissed",
        lambda: desktop.toolbar_background() == toolbar,
    )

    def selected():
        desktop.key("ctrl+f", "Down", "ctrl+c")
        return desktop.clipboard() == ridge

    desktop.wait("first library record", selected)
    desktop.click(1260, 31)
    desktop.wait("list editor action", lambda: dark(desktop, 1248, 292, 90, 14))
    desktop.click(1280, 296)
    desktop.wait(
        "list editor with a rendered citation",
        lambda: (
            desktop.window() != main
            and dark(desktop, 18, 125, 78, 18)
            and preview_enabled(desktop)
        ),
    )
    desktop.click(1390, 26)
    desktop.wait("list shelf", lambda: dark(desktop, 1019, 378, 83, 19))
    desktop.click(1052, 387)
    desktop.wait("review saved list", lambda: dark(desktop, 1024, 590, 62, 15))
    desktop.click(1054, 597)
    desktop.wait("saved page in list editor", lambda: copied_page(desktop))
    site_action(desktop, 141)
    desktop.wait(
        "two occurrences",
        lambda: dark(desktop, 18, 187, 78, 18) and preview_enabled(desktop),
    )
    desktop.copy("untouched")
    editor_toolbar = desktop.toolbar_background()
    desktop.click(100, 862)
    # The project path can wrap, moving the footer of the centered dialog.
    # Locate the enabled Update button by its solid navy fill above/below
    # the label. A disabled button or a line of blue text must not qualify.
    button_y = None

    def review_ready():
        nonlocal button_y
        top, width, height = 600, 110, 130
        image = desktop.pixels(910, top, width, height)
        stride = width * 3
        navy = bytes.fromhex("00468b")
        rows = [
            y
            for y in range(height)
            if image[y * stride : (y + 1) * stride].count(navy) >= 60
        ]
        if rows and 18 <= rows[-1] - rows[0] <= 26:
            button_y = top + (rows[0] + rows[-1]) // 2
            return True
        return False

    desktop.wait("project change preview", review_ready)
    if json.loads(target.read_bytes()):
        raise AssertionError("Published before confirming")
    desktop.click(965, button_y)
    desktop.wait("one distinct work", lambda: bool(json.loads(target.read_bytes())))

    # The file is published before the confirmation overlay fades away.
    # The Copy button is dark even behind that overlay. Wait for two frames
    # of the unobscured editor and the newly rendered transfer status.
    def transferred():
        if desktop.toolbar_background() != editor_toolbar or not preview_enabled(
            desktop
        ):
            return None
        status = desktop.pixels(16, 812, 280, 17)
        if any(r - b > 90 for r, b in zip(status[::3], status[2::3], strict=True)):
            return status
        return None

    wait_for_control(desktop, "list editor after project transfer", transferred)
    if target.read_bytes() != output or tracked.read_bytes() != output:
        raise AssertionError("Incorrect project file or tracked bibliography changed")
    if desktop.clipboard() != "untouched":
        raise AssertionError("Transferring a list replaced the clipboard")
    if tomllib.loads(library.read_text(encoding="utf-8"))["papers"] != original:
        raise AssertionError("Transferring references changed a saved list")
    guard(desktop, main)
    desktop.click(940, 497)
    desktop.wait("list editor closed", lambda: desktop.window() == main)
    print("Citation list editor, repeated site and project transfer passed")


def exercise_writing(desktop, ridge):
    with desktop.start(path=desktop.db):
        save(desktop, ridge)
    with desktop.start(path=desktop.db):
        reopen(desktop, ridge, track=True)
    with desktop.start(path=desktop.db):
        transfer_list(desktop, ridge)
