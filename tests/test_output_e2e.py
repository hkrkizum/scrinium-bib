"""Preview and copy the current saved reference, independent of the manuscript."""

from test_writing_e2e import manager, preview_enabled


def cancel_style_edit(desktop):
    """An editor draft survives dismissing the warning, until explicit discard."""

    def verify_prefix():
        # Send the shortcut once. Replaying keystrokes while waiting for the
        # clipboard can itself change the draft during focus transitions.
        desktop.copy("pending")
        desktop.click(86, 218)
        desktop.key("ctrl+a", "ctrl+c")
        desktop.wait("style prefix text", lambda: desktop.clipboard() == "draftprefix")

    def prefix():
        # Leave out the blinking caret at the start of the input.
        return desktop.pixels(24, 210, 133, 16)

    def discard_visible():
        rgb = desktop.pixels(840, 468, 75, 50)
        return any(red > blue + 150 for red, blue in zip(rgb[::3], rgb[2::3]))

    desktop.click(1415, 26)
    desktop.wait("style editor", lambda: max(desktop.pixels(26, 779, 4, 4)) < 155)
    desktop.click(86, 218)
    desktop.key("ctrl+a")
    desktop.type("draftprefix")
    verify_prefix()
    desktop.key("Home")
    desktop.wait("unselected prefix", lambda: prefix()[::3].count(255) > 1700)
    original = prefix()
    desktop.key("Escape")
    desktop.wait("style discard confirmation", discard_visible)
    desktop.key("Escape")
    # A prompt still on screen owns focus. Do not send clicks or clipboard
    # shortcuts to it while the window is returning focus to the editor.
    desktop.wait("style confirmation dismissed", lambda: not discard_visible())
    desktop.wait("retained style draft", lambda: prefix() == original)
    verify_prefix()
    desktop.key("Escape")
    desktop.wait("second discard confirmation", discard_visible)
    desktop.click(869, 490)
    desktop.wait("editor closed without saving", lambda: preview_enabled(desktop))


def check_style_sidebar(desktop):
    """Each section can be folded without losing a typed search or the preview."""

    def empty(y):
        return min(desktop.pixels(12, y, 300, 45)) > 215

    desktop.click(80, 111)
    desktop.type("absentstyle")
    desktop.wait("no matching style", lambda: not empty(235) and empty(305))
    desktop.click(45, 212)
    desktop.wait("installed styles folded", lambda: empty(235))
    desktop.click(45, 74)
    desktop.wait("style filters folded", lambda: empty(145))
    desktop.click(45, 116)
    desktop.wait("results move up while filters stay folded", lambda: not empty(145))
    desktop.click(45, 74)
    desktop.wait("filter controls restored", lambda: not empty(235))
    desktop.copy("waiting")
    desktop.click(80, 111)
    desktop.key("ctrl+a", "ctrl+c")
    desktop.wait("saved style query", lambda: desktop.clipboard() == "absentstyle")
    desktop.click(302, 74)
    desktop.wait("catalog reset", lambda: not empty(305) and preview_enabled(desktop))


def exercise_output(desktop):
    def dark(x, y, width, height):
        return min(desktop.pixels(x, y, width, height)) < 100

    def copied(y, expected):
        # The selected style is loaded asynchronously and may still be pending.
        if not dark(1510, y - 5, 65, 10):
            return False
        desktop.copy("pending")
        desktop.click(1532, y)
        return desktop.clipboard() == expected

    with desktop.start(path=desktop.db):
        desktop.wait("first title", lambda: dark(500, 255, 42, 17))
        desktop.click(540, 265)
        # The registration form also has a dark label at the title position.
        # Wait for both the selected preview tab and the saved title before
        # clicking the output tab, which is disabled while details load.
        desktop.wait(
            "saved preview",
            lambda: (
                dark(1230, 118, 52, 3) and min(desktop.pixels(1222, 287, 46, 12)) < 50
            ),
        )
        desktop.click(1376, 127)
        desktop.wait("selected output tab", lambda: dark(1374, 118, 8, 3))
        desktop.wait("NLM citation", lambda: copied(295, "(1)"))
        desktop.wait("NLM bibliography", lambda: copied(393, "1. alpine."))
        desktop.click(1380, 216)
        desktop.wait("APA option", lambda: dark(1200, 272, 102, 11))
        desktop.click(1265, 277)
        desktop.wait("APA citation", lambda: copied(295, "(Alpine, n.d.)"))
        desktop.click(540, 297)
        desktop.click(540, 265)
        desktop.click(540, 297)
        desktop.wait("last saved reference", lambda: copied(393, "boreal. (n.d.)."))
        # Plain row clicks follow the current tab. Explicit menu actions
        # must open the named tab even when a different one is active.
        desktop.right_click(540, 265)
        desktop.wait("row menu", lambda: dark(554, 277, 54, 12))
        desktop.click(586, 282)
        desktop.wait("metadata tab", lambda: dark(1230, 118, 52, 3))
        desktop.right_click(540, 297)
        desktop.wait("output menu item", lambda: dark(554, 365, 82, 12))
        desktop.click(610, 370)
        desktop.wait("output from menu", lambda: copied(393, "boreal. (n.d.)."))
        # Leave the manager open after duplicating NLM. The selected row
        # and its APA trial must survive the change to the list of styles.
        main = desktop.window()
        desktop.open_style_manager()
        manager(desktop, main)
        check_style_sidebar(desktop)
        cancel_style_edit(desktop)
        desktop.click(55, 832)
        # The menu is clamped to the window edge, below the content footer.
        desktop.wait("manage styles", lambda: dark(49, 769, 65, 11))
        desktop.click(98, 774)
        desktop.wait("duplicate style", lambda: dark(1460, 70, 10, 12))
        desktop.click(525, 76)
        desktop.type("My house format")
        desktop.click(1475, 76)
        catalog = desktop.config.parent / "styles" / "catalog.json"
        desktop.wait(
            "new style saved",
            lambda: (
                catalog.is_file()
                and b"My house format" in catalog.read_bytes()
                and preview_enabled(desktop)
            ),
        )
        desktop.key("alt+j")
        desktop.wait("back to library", lambda: desktop.window() == main)
        desktop.wait("retained trial", lambda: copied(295, "(Boreal, n.d.)"))
        desktop.click(1378, 216)
        desktop.wait("new style in output tab", lambda: dark(1160, 476, 38, 12))
        desktop.click(1200, 482)
        desktop.wait("new style applied", lambda: copied(295, "(1)"))
        desktop.key("alt+j")
        desktop.wait("same manager", lambda: desktop.window() != main)
        desktop.key("Escape")
        desktop.wait("closed manager", lambda: desktop.window() == main)
        desktop.click(1260, 127)
        desktop.wait("back to metadata", lambda: dark(1230, 118, 52, 3))
        print("NLM and APA preview, formatted copy and rapid navigation passed")
