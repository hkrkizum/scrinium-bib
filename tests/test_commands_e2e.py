"""Drive library key bindings on the private desktop, including a restart."""


def exercise_commands(desktop):
    path = desktop.config.with_name("shortcuts.toml")

    def picker():
        return min(desktop.pixels(492, 226, 185, 22)) < 100

    # Invalid preferences must not prevent access to the library.
    path.parent.mkdir(exist_ok=True)
    bad = '[bindings]\nfind = "Ctrl+S"\n'
    path.write_text(bad)
    with desktop.start():
        desktop.key("ctrl+shift+p")
        desktop.wait("defaults after invalid settings", lambda: picker())
        desktop.key("Escape")
    if path.read_text() != bad:
        raise AssertionError("Invalid preferences were overwritten")
    path.unlink()

    def recording():
        return min(desktop.pixels(493, 386, 180, 30)) < 100

    def open_editor():
        desktop.key("ctrl+shift+p")
        desktop.wait("palette", picker)
        desktop.type("remap")
        desktop.key("Return")
        desktop.wait("mapping editor", picker)
        desktop.type("focus")
        desktop.key("Return")
        desktop.wait("recording Find shortcut", recording)

    def close_editor():
        desktop.key("Escape")
        desktop.wait("mapping editor closed", lambda: not picker())

    def assignment():
        return path.read_text() if path.is_file() else ""

    with desktop.start():
        open_editor()
        desktop.key("ctrl+s", "Return")
        if path.exists() or not recording():
            raise AssertionError("Conflict with Save was accepted")
        desktop.key("BackSpace", "ctrl+k", "ctrl+f", "Return")
        desktop.wait(
            "saved assignment", lambda: 'find = "Ctrl+K Ctrl+F"' in assignment()
        )
        desktop.wait("recording ended", picker)
        close_editor()

    with desktop.start(path=desktop.db):
        # The status strip changes on the first stroke and reverts on Esc.
        def strip():
            return desktop.pixels(130, 871, 120, 14)

        idle = strip()
        desktop.key("ctrl+k")
        desktop.wait("pending chord in status bar", lambda: min(strip()) < 120)
        desktop.key("Escape")
        desktop.wait("cleared chord in status bar", lambda: strip() == idle)
        desktop.key("ctrl+shift+p")
        desktop.wait("find in command palette", picker)
        desktop.type("search find focus")
        desktop.key("Return")
        desktop.wait(
            "search focus confirmed in status bar",
            lambda: not picker() and min(desktop.pixels(84, 871, 55, 14)) < 120,
        )
        desktop.type("persisted")
        desktop.key("ctrl+k", "ctrl+f", "ctrl+c")
        desktop.wait(
            "second stroke focused and selected text after restart",
            lambda: desktop.clipboard() == "persisted",
        )
        desktop.key("ctrl+k", "ctrl+s")
        desktop.wait(
            "help via chord", lambda: min(desktop.pixels(450, 280, 400, 55)) < 80
        )
        desktop.key("Escape")
        desktop.wait(
            "closed help", lambda: min(desktop.pixels(450, 280, 400, 55)) > 100
        )
        open_editor()
        desktop.key("ctrl+f", "Return")
        desktop.wait("assignment restored", lambda: "find" not in assignment())
        desktop.wait("recording ended", picker)
        close_editor()
    print("Palette, binding conflict, chord, restart, text copy and help passed")
