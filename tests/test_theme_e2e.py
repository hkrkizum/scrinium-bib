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

    def toolbar(color):
        # The dialog scrim fades after dismissal. A single intermediate
        # frame is neither the saved color nor a reliable restart baseline.
        return desktop.pixels(698, 30, 3, 3) == bytes.fromhex(color) * 9

    with desktop.start(path=desktop.db):
        desktop.wait("initial light toolbar", lambda: toolbar("ffffff"))
        choose(True)
        desktop.click(1146, 668)  # Cancel on the right
        desktop.wait(
            "theme cancelled", lambda: toolbar("ffffff") and not blue(414, 401)
        )
        if saved():
            raise AssertionError("Cancelling changed the theme")
        choose(True)
        desktop.click(1044, 665)  # Save on the left
        desktop.wait("saved dark appearance", lambda: saved() == "dark")
        desktop.wait("dark toolbar", lambda: toolbar("1b2735"))

    with desktop.start(path=desktop.db):
        desktop.wait("restored dark toolbar", lambda: toolbar("1b2735"))
        choose(False)
        desktop.click(1044, 665)  # Save on the left
        desktop.wait("light toolbar", lambda: toolbar("ffffff") and not saved())
        print("Theme cancellation, live save, restart and light reset passed")
