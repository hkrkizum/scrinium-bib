"""Move a real unsaved research draft, compare it, then resume in its window."""


def exercise_workspace(d):
    def visible(name, x, y):
        d.wait(name, lambda: min(d.pixels(x, y, 48, 12)) < 100)

    def active_editor():
        # The active tab has a navy bottom border across the entire tab.
        return min(d.pixels(90, 32, 38, 2)[::3]) < 16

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
        visible("library beside draft", 64, 436)
        visible("draft beside library", 1037, 130)
        d.click(1503, 17)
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
