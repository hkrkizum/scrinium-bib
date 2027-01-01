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

    def selected(x, y=254):
        red, _, blue = desktop.pixels(x, y, 1, 1)
        return blue - red > 70

    def choose(x):
        desktop.open_settings()
        desktop.wait("general settings", lambda: selected(414, 282))
        desktop.click(x, 260)
        desktop.wait("language staged", lambda: selected(x - 22))

    def closed():
        desktop.wait("settings closed", lambda: not selected(414, 282))

    def new_project(query):
        # The default CSL JSON button has a solid fill in either language.
        def project_form():
            rgb = desktop.pixels(514, 466, 80, 42)
            pixels = zip(rgb[::3], rgb[2::3], strict=True)
            return sum(b - r > 90 for r, b in pixels) > 500

        desktop.key("ctrl+shift+p")
        desktop.wait("palette", lambda: min(desktop.pixels(492, 226, 185, 22)) < 100)
        desktop.copy(query)
        desktop.key("ctrl+v", "Return")
        desktop.wait("first palette result opens a new project", project_form)
        desktop.key("Escape")
        desktop.wait("cancel new project", lambda: not project_form())

    with desktop.start(path=desktop.db):
        japanese = header()
        new_project("create new pro")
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
        new_project("nwprj")

    with desktop.start(path=desktop.db):
        desktop.wait("English after restart", lambda: header() == english)
        # Japanese "New project" in the English UI, without an IME.
        new_project("\u65b0\u898f\u30d7\u30ed\u30b8\u30a7\u30af\u30c8")
        choose(794)
        desktop.click(1044, 665)
        desktop.wait("Japanese saved", lambda: saved() == "ja")
        closed()
        desktop.wait("restored Japanese UI", lambda: header() == japanese)
    print("UI language cancel, live switch, input preservation and restart passed")
    print("Bilingual fuzzy palette and first-result dispatch passed")
