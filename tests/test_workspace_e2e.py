"""Move a real unsaved research draft, compare it, then resume in its window."""


def exercise_workspace(d):
    def visible(name, x, y):
        d.wait(name, lambda: min(d.pixels(x, y, 48, 12)) < 100)

    def active_editor():
        # The active tab has a navy bottom border across the entire tab.
        return min(d.pixels(90, 32, 38, 2)[::3]) < 16

    def drag_tab(start, end):
        # GPUI starts a drag once the pointer leaves the tab's press point.
        # Move over the destination separately so that it receives a drop.
        from test_library_e2e import xdo

        window = d.window()
        xdo("mousemove", "--window", window, str(start), "17")
        xdo("mousedown", "1")
        try:
            xdo("mousemove", "--window", window, str(start + 16), "17")
            xdo("sleep", "0.1", "mousemove", "--window", window, str(end), "17")
        finally:
            xdo("mouseup", "1")

    def library_active(x):
        return max(d.pixels(x + 12, 32, 30, 1)[::3]) < 16

    def divider_at(x):
        # The same separator must span the tab bar, toolbar, body and status bar.
        line = d.pixels(x - 1, 0, 2, 884)
        return line[:3] in (b"\xdc\xe3\xe8", b"\x00\x46\x8b") and line == line[:3] * (
            884 * 2
        )

    with d.start(path=d.db):
        library = d.window()
        visible("research entry", 64, 400)
        d.click(118, 405)
        d.wait("new research window", lambda: d.window() != library)
        visible("create project", 72, 58)
        d.click(104, 66)
        visible("project templates", 804, 239)
        d.type("Workspace")
        visible("unsaved name", 236, 94)
        d.click(1544, 875)
        d.wait("attached to library", lambda: d.window() == library)
        visible("pinned draft", 236, 128)
        d.click(35, 17)
        visible("library in first tab", 64, 434)
        d.click(96, 17)
        d.wait("reactivated draft", active_editor)
        d.click(1405, 17)
        d.wait("full-height group divider", lambda: divider_at(800))
        visible("library tab in left group", 12, 9)
        visible("draft tab in right group", 820, 9)
        visible("draft beside library", 1037, 130)
        d.drag(800, 720, 380)
        d.wait("resized group divider", lambda: divider_at(720))
        visible("draft follows its tab", 957, 130)
        d.drag(720, 800, 380)
        d.wait("restored group divider", lambda: divider_at(800))
        drag_tab(35, 926)
        d.wait("library active on the right", lambda: library_active(803))
        visible("draft moved to left group", 236, 130)
        drag_tab(840, 100)
        d.wait("library active on the left", lambda: library_active(0))
        visible("draft moved back to right group", 1037, 130)
        d.click(1550, 17)
        d.wait("detached from library", lambda: d.window() != library)
        visible("restored draft", 236, 94)
        d.click(246, 100)
        d.copy("pending")
        d.key("ctrl+a", "ctrl+c")
        d.wait("same input after reparenting", lambda: d.clipboard() == "Workspace")
        d.key("Escape")
        visible("project list", 72, 58)
        d.key("Escape")
        d.wait("popup closed", lambda: d.window() == library)
        visible("main library still open", 64, 400)
        d.click(1492, 31)
        d.wait("settings dialog", lambda: min(d.pixels(414, 254, 3, 3)) < 20)
        d.click(597, 665)
        d.wait("settings tab", active_editor)
        d.key("Escape")
        d.wait("settings closed", lambda: not active_editor())
        visible("library after closing settings", 64, 400)
