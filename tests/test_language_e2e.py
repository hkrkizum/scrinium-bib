"""Switch the live UI in both directions and retain search input and preferences."""

import tomllib


def exercise_language(desktop):
    def saved():
        if not desktop.config.exists():
            return "ja"
        return tomllib.loads(desktop.config.read_text(encoding="utf-8")).get(
            "language", "ja"
        )

    def header():
        # The Library menu caption changes, independently of the project name.
        return desktop.pixels(243, 22, 64, 18)

    def selected(x):
        red, _, blue = desktop.pixels(x, 254, 1, 1)
        return blue - red > 70

    def choose(x):
        desktop.click(1492, 31)
        desktop.wait("general settings", lambda: selected(414))
        desktop.click(x, 260)
        desktop.wait("language staged", lambda: selected(x - 22))

    def closed():
        desktop.wait("settings closed", lambda: not selected(414))

    with desktop.start(path=desktop.db):
        japanese = header()
        desktop.key("ctrl+f")
        desktop.type("preserved")
        choose(864)
        desktop.key("Escape")
        closed()
        desktop.wait("language cancelled", lambda: header() == japanese)
        if saved() != "ja":
            raise AssertionError("Cancel changed language")
        choose(864)
        desktop.click(1044, 665)
        desktop.wait("English saved", lambda: saved() == "en")
        closed()
        desktop.wait("live English UI", lambda: header() != japanese)
        desktop.key("ctrl+f", "ctrl+c")
        desktop.wait("search text retained", lambda: desktop.clipboard() == "preserved")
        english = header()

    with desktop.start(path=desktop.db):
        desktop.wait("English after restart", lambda: header() == english)
        choose(794)
        desktop.click(1044, 665)
        desktop.wait("Japanese saved", lambda: saved() == "ja")
        closed()
        desktop.wait("restored Japanese UI", lambda: header() == japanese)
    print("UI language cancel, live switch, input preservation and restart passed")
