"""Choose a non-default font in the settings dialog and verify live rendering."""

import tomllib


def exercise_font(desktop):
    family = "BIZ UDGothic"  # The Nix desktop also supplies the default BIZ UDPGothic.

    def saved_family():
        if not desktop.config.exists():
            return ""
        return tomllib.loads(desktop.config.read_text(encoding="utf-8")).get(
            "font_family", ""
        )

    def header():
        return desktop.pixels(90, 18, 112, 28)

    def display_active():
        return min(desktop.pixels(414, 401, 3, 3)) < 20

    def choose():
        desktop.click(1520, 31)
        desktop.wait(
            "settings dialog", lambda: min(desktop.pixels(414, 254, 3, 3)) < 20
        )
        desktop.click(466, 401)
        desktop.wait("display settings", display_active)
        sample = desktop.pixels(870, 316, 205, 22)
        desktop.click(916, 291)
        desktop.wait(
            "font choices", lambda: min(desktop.pixels(774, 344, 65, 14)) < 120
        )
        desktop.click(893, 319)
        desktop.type(family)
        # The first item now contains a matching name instead of the shorter
        # default label. Searching avoids relying on the OS font order.
        desktop.wait(
            "filtered font", lambda: min(desktop.pixels(856, 344, 24, 14)) < 150
        )
        desktop.click(805, 352)
        desktop.wait(
            "updated sample",
            lambda: (
                min(desktop.pixels(772, 356, 23, 16)) < 120
                and desktop.pixels(870, 316, 205, 22) != sample
            ),
        )

    with desktop.start():
        original = header()
        choose()
        desktop.click(1146, 668)  # Cancel on the right
        desktop.wait("cancelled font change", lambda: header() == original)
        if saved_family():
            raise AssertionError("Cancel persisted the preview")
        choose()
        desktop.key("Escape")
        desktop.wait(
            "discarded preview with Escape",
            lambda: not display_active() and header() == original,
        )
        if saved_family():
            raise AssertionError("Escape persisted the preview")
        choose()
        desktop.click(1044, 665)  # Save on the left
        desktop.wait("font saved", lambda: saved_family() == family)
        desktop.wait("settings dialog closed", lambda: not display_active())
        desktop.wait("changed header", lambda: header() != original)
        changed = header()
    with desktop.start(path=desktop.db):
        desktop.wait("same font after restart", lambda: header() == changed)

    # Simulate transferring settings to a device where this family is missing.
    missing = "Unavailable Scrinium Test Font"
    config = desktop.config.read_text(encoding="utf-8")
    desktop.config.write_text(config.replace(family, missing), encoding="utf-8")
    with desktop.start(path=desktop.db):
        desktop.wait("fallback font", lambda: header() == original)
    if saved_family() != missing:
        raise AssertionError("Fallback erased the preferred font")
    print("Font preview, cancel, save, restart and fallback passed")
