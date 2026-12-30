"""Check a project against two selected manuscripts without modifying either."""


def exercise_scan(desktop, bibliography):
    folder = bibliography.parent
    before = bibliography.read_bytes()
    chapters = {
        folder / "chapter.qmd": b"- A\n    - [@ridge, p. 4]\n<!-- @hidden -->\n",
        folder / "appendix.qmd": b"[-@unlisted]\n@ridge\n",
    }
    for chapter, content in chapters.items():
        chapter.write_bytes(content)

    def missing_key():
        rgb = desktop.pixels(432, 401, 68, 15)
        # While the scan is pending the file path occupies this same area.
        # Its subpixel antialiasing can be orange, but not the saturated red
        # of the unknown-key label in the first result.
        return any(red - green > 125 for red, green in zip(rgb[::3], rgb[1::3]))

    # The bibliography tab opens the active writing project. Both paths are
    # relative to its output directory, which differs from the library root.
    desktop.click(1440, 870)
    desktop.wait("project tab", lambda: min(desktop.pixels(1370, 174, 64, 14)) < 100)
    desktop.click(1390, 181)
    desktop.wait("chapter input", lambda: min(desktop.pixels(435, 367, 120, 14)) < 90)
    desktop.copy("chapter.qmd\nappendix.qmd")
    desktop.key("ctrl+a", "ctrl+v")
    desktop.wait("comparison ready", lambda: min(desktop.pixels(1018, 508, 5, 10)) < 40)
    desktop.click(1050, 514)
    desktop.wait("unregistered key warning", missing_key)

    # Copy each status in turn. The last two rows are distinct occurrences of
    # the same citation, now from different chapters.
    for row, key in enumerate(["unlisted", "forest", "ridge", "ridge"]):
        desktop.copy("pending")
        desktop.click(612, 409 + row * 34)
        desktop.wait(
            f"cross-check row {row + 1}", lambda key=key: desktop.clipboard() == key
        )
    desktop.key("Escape")
    desktop.wait("close cross-check", lambda: not missing_key())

    if bibliography.read_bytes() != before:
        raise AssertionError("Cross-check changed the bibliography")
    for chapter, content in chapters.items():
        if chapter.read_bytes() != content:
            raise AssertionError("Cross-check changed a manuscript")
    print("Project manuscript reconciliation and read-only key copy passed")
