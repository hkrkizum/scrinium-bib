"""Move a real unsaved research draft, compare it, then resume in its window."""


def exercise_workspace(d):
    nav_height = 64
    tab_y = nav_height + 17

    def toolbar():
        # Sample the brand and the global actions at opposite ends of the bar.
        return d.pixels(44, 18, 140, 28), d.pixels(1415, 18, 166, 28)

    def shared_status():
        return d.pixels(798, 871, 4, 4) == bytes.fromhex("eaf0f3") * 16

    def visible(name, x, y):
        d.wait(name, lambda: min(d.pixels(x, y, 48, 12)) < 100)

    def active_editor():
        # The active tab has a navy bottom border across the entire tab.
        return max(d.pixels(90, nav_height + 32, 38, 1)[::3]) < 16

    def drag_tab(start, end):
        # GPUI starts a drag once the pointer leaves the tab's press point.
        # Move over the destination separately so that it receives a drop.
        from test_library_e2e import xdo

        window = d.window()
        xdo("mousemove", "--window", window, str(start), str(tab_y))
        xdo("mousedown", "1")
        try:
            xdo("mousemove", "--window", window, str(start + 16), str(tab_y))
            xdo("sleep", "0.1", "mousemove", "--window", window, str(end), str(tab_y))
        finally:
            xdo("mouseup", "1")

    def verify_search():
        # Do not click inside the library. Its shortcuts must already work.
        d.copy("pending")
        d.key("ctrl+f", "ctrl+a")
        d.type("tabfocus")
        d.key("ctrl+a", "ctrl+c")
        d.wait("library search after tab change", lambda: d.clipboard() == "tabfocus")
        d.key("BackSpace", "Return")

    def library_active(x):
        return max(d.pixels(x + 12, nav_height + 32, 30, 1)[::3]) < 16

    def divider_at(x):
        # Each group starts directly underneath the shared navigation bar.
        height = 866 - nav_height
        line = d.pixels(x - 1, nav_height, 2, height)
        return line[:3] in (b"\xdc\xe3\xe8", b"\x00\x46\x8b") and line == line[:3] * (
            height * 2
        )

    with d.start(path=d.db):
        library = d.window()
        visible("research entry", 64, 400)
        original = toolbar()
        d.click(118, 405)
        d.wait("new research window", lambda: d.window() != library)
        visible("create project", 72, 58)
        d.click(100, 28)
        d.wait("project actions folded", lambda: min(d.pixels(72, 58, 48, 12)) > 170)
        d.click(100, 28)
        visible("project actions restored", 72, 58)
        d.click(104, 66)
        visible("project templates", 804, 239)
        d.type("Workspace")
        visible("unsaved name", 236, 94)
        d.click(23, 28)
        visible("draft moves beside folded sidebar", 75, 94)
        d.click(1544, 875)
        d.wait("attached to library", lambda: d.window() == library)
        d.wait("global actions above pinned draft", lambda: toolbar() == original)
        d.wait("shared status below pinned draft", shared_status)
        d.open_settings()
        d.wait("settings over draft", lambda: min(d.pixels(414, 282, 3, 3)) < 20)
        d.key("Escape")
        d.wait(
            "same tab after settings", lambda: active_editor() and toolbar() == original
        )
        visible("pinned draft with icon rail", 75, nav_height + 128)
        d.click(22, nav_height + 62)
        visible("pinned draft with sidebar", 236, nav_height + 128)
        d.click(35, tab_y)
        visible("library in first tab", 64, 434)
        verify_search()
        d.click(96, tab_y)
        d.wait("reactivated draft", active_editor)
        d.click(1405, tab_y)
        d.wait("group divider below toolbar", lambda: divider_at(800))
        visible("library tab in left group", 12, nav_height + 9)
        visible("draft tab in right group", 820, nav_height + 9)
        d.wait("status below both groups", shared_status)
        visible("draft beside library", 1037, nav_height + 130)

        # A compact group starts with two rails. Its own footer controls
        # reveal each panel without taking space from the other group.
        def heading():
            return d.pixels(60, nav_height + 51, 128, 18)

        list_title = heading()
        for x, side in ((21, "library sidebar"), (777, "inspector")):
            d.click(x, 846)
            d.wait(f"{side} opened", lambda: heading() != list_title)
            d.wait(f"{side} keeps divider", lambda: divider_at(800))
            d.click(x, 846)
            d.wait(f"{side} closed", lambda: heading() == list_title)
        d.click(825, nav_height + 62)
        visible("right tab frees space", 878, nav_height + 130)
        d.wait("library group keeps its width", lambda: divider_at(800))
        d.click(825, nav_height + 62)
        visible("right sidebar restored", 1037, nav_height + 130)
        d.drag(800, 720, 380)
        d.wait("resized group divider", lambda: divider_at(720))
        visible("draft follows its tab", 957, nav_height + 130)
        d.drag(720, 800, 380)
        d.wait("restored group divider", lambda: divider_at(800))
        d.wait("global actions with groups", lambda: toolbar() == original)
        drag_tab(35, 926)
        d.wait("library active on the right", lambda: library_active(803))
        visible("draft moved to left group", 236, nav_height + 130)
        d.wait("global actions after swapping groups", lambda: toolbar() == original)
        drag_tab(840, 100)
        d.wait("library active on the left", lambda: library_active(0))
        visible("draft moved back to right group", 1037, nav_height + 130)
        d.click(1550, tab_y)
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
        d.open_settings()
        d.wait("settings dialog", lambda: min(d.pixels(414, 282, 3, 3)) < 20)
        d.click(597, 665)
        d.wait("settings tab", active_editor)
        d.key("Escape")
        d.wait("settings closed", lambda: not active_editor())
        visible("library after closing settings", 64, 400)
        verify_search()
