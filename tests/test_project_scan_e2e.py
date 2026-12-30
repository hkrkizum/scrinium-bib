"""Check manuscript declarations, key occurrences and repair without writing."""

import time


def exercise_scan(desktop, bibliography):
    folder = bibliography.parent
    before = bibliography.read_bytes()
    declaration = b"---\nbibliography: references.json\n---\n"
    chapters = {
        folder / "chapter.qmd": declaration
        + b"- A\n    - [@ridge, p. 4]\n<!-- @hidden -->\n",
        folder / "appendix.qmd": declaration + b"[-@unlisted; @ridge]\n@ridge\n",
        folder / "different.qmd": b"---\nbibliography: other.json\n---\n[@ridge]\n",
    }
    for chapter, content in chapters.items():
        chapter.write_bytes(content)

    def warning_at(y):
        rgb = desktop.pixels(432, y - 7, 68, 15)
        # The path may occupy this area while scanning. Wait for the red
        # warning, not orange subpixel antialiasing on a filename.
        return any(red - green > 125 for red, green in zip(rgb[::3], rgb[1::3]))

    def open_panel(y, ready, description):
        # A closing overlay can still receive pointer events after the first
        # undimmed frame. Only retry the launcher on the project tab, never
        # inside the next dialog or after entering text.
        retry_after = 0.0

        def opened():
            nonlocal retry_after
            if desktop.toolbar_background() != toolbar:
                return ready()
            if (
                time.monotonic() >= retry_after
                and min(desktop.pixels(1370, y - 7, 64, 14)) < 100
            ):
                desktop.click(1390, y)
                retry_after = time.monotonic() + 1
            return False

        desktop.wait(description, opened)

    def scan(paths):
        open_panel(
            181, lambda: min(desktop.pixels(435, 367, 120, 14)) < 90, "chapter input"
        )
        desktop.copy(paths)
        desktop.key("ctrl+a", "ctrl+v")
        desktop.wait(
            "comparison ready", lambda: min(desktop.pixels(1018, 508, 5, 10)) < 40
        )
        desktop.click(1050, 514)

    def copy_row(y, key):
        desktop.copy("pending")
        desktop.click(612, y)
        desktop.wait(f"cross-check row {y}", lambda: desktop.clipboard() == key)

    def dismiss():
        desktop.key("Escape")
        desktop.wait(
            "dialog dismissed", lambda: desktop.toolbar_background() == toolbar
        )

    # Paths resolve relative to the active project, not the library root.
    desktop.click(1440, 870)
    desktop.wait("project tab", lambda: min(desktop.pixels(1370, 174, 64, 14)) < 100)
    toolbar = desktop.toolbar_background()
    scan("chapter.qmd\nappendix.qmd")
    desktop.wait("unregistered key warning", lambda: warning_at(487))

    # Two matching declarations precede the key rows. Three citation
    # positions yield four occurrences plus a single bibliography-only key.
    for row, key in enumerate(["unlisted", "forest", "ridge", "ridge", "ridge"]):
        copy_row(487 + row * 34, key)
    dismiss()

    # A different output path leaves the citation visible but the unused
    # bibliography entries cannot be determined. No forest row precedes ridge.
    scan("different.qmd")
    desktop.wait("bibliography mismatch", lambda: warning_at(432) and warning_at(398))
    copy_row(467, "ridge")
    dismiss()

    open_panel(
        211, lambda: min(desktop.pixels(440, 353, 80, 15)) < 90, "repair candidates"
    )
    desktop.click(482, 360)
    desktop.wait("lookup result", lambda: min(desktop.pixels(1098, 346, 64, 15)) < 90)
    desktop.click(500, 291)
    desktop.copy("pending")
    desktop.key("ctrl+a", "ctrl+c")
    desktop.wait("repair by selected key", lambda: desktop.clipboard() == "forest")
    dismiss()

    if bibliography.read_bytes() != before or (folder / "other.json").exists():
        raise AssertionError("Cross-check or repair preview changed the bibliography")
    for chapter, content in chapters.items():
        if chapter.read_bytes() != content:
            raise AssertionError("Cross-check or repair preview changed a manuscript")
    print("Project declarations, key occurrences and read-only repair lookup passed")
