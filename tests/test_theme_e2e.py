"""Save both appearance modes and check a fresh native window."""

import tomllib


def exercise_theme(desktop):
    def blue(x, y):
        red, _, blue = desktop.pixels(x, y, 1, 1)
        return blue - red > 85

    def choose(dark):
        desktop.click(1520, 31)
        desktop.wait("settings open", lambda: blue(414, 254))
        desktop.click(466, 401)
        desktop.wait("display settings", lambda: blue(414, 401))
        desktop.click(851 if dark else 791, 439)
        desktop.wait("theme choice", lambda: blue(826 if dark else 769, 439))

    def saved():
        if not desktop.config.is_file():
            return None
        return tomllib.loads(desktop.config.read_text(encoding="utf-8")).get("theme")

    def header():
        return desktop.pixels(698, 30, 3, 3)

    with desktop.start(path=desktop.db):
        light = header()
        choose(True)
        desktop.click(1050, 668)
        desktop.wait("theme cancelled", lambda: not blue(414, 401))
        if saved() or header() != light:
            raise AssertionError("Cancelling changed the theme")
        choose(True)
        desktop.click(1146, 665)
        desktop.wait("saved dark appearance", lambda: saved() == "dark")
        desktop.wait("dark toolbar", lambda: max(header()) < 100)
        dark = header()

    with desktop.start(path=desktop.db):
        desktop.wait("restored dark toolbar", lambda: header() == dark)
        choose(False)
        desktop.click(1146, 665)
        desktop.wait("light toolbar", lambda: header() == light and not saved())
        print("Theme cancellation, live save, restart and light reset passed")
