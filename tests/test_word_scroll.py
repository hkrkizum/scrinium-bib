"""Check navigation using a real three-page DOCX in the Linux desktop test."""

import os
import time
from unittest.mock import patch
from zipfile import ZipFile

from test_library_e2e import xdo
from test_word_drafts import write_draft


def exercise_scroll(desktop, root):
    path = root / "original.docx"
    original = path.read_bytes()
    try:
        write_draft(
            path,
            extra=(
                '<w:p><w:r><w:br w:type="page"/><w:t>Second sheet.</w:t></w:r></w:p>'
                '<w:p><w:r><w:br w:type="page"/><w:t>'
                "Only on this third page is there enough text to extend beyond the midpoint of the page."
                "</w:t></w:r></w:p>"
            ),
        )
        with (
            patch.dict(
                os.environ,
                SCRINIUM_CONFIG_DIR=str(root / "config"),
                SCRINIUM_TEST_NO_WATCH="1",
            ),
            desktop.start(path=root / "library.sqlite3"),
        ):
            exercise_pages(desktop, path, original)
    finally:
        path.write_bytes(original)
    print("Word page jump, scrolling, saved view and shorter revision passed")


def exercise_pages(desktop, path, original):
    def ink(x, y, w, h):
        return len(set(desktop.pixels(x, y, w, h))) > 16

    def first():
        return ink(185, 320, 160, 105) and not third()

    def second():
        return ink(185, 223, 210, 91) and not first() and not third()

    def third():
        # Only the third sheet extends beyond the center. The first sheet
        # also has a literal Pandoc-like comment ending near x=710.
        return ink(920, 223, 150, 91)

    def third_at_actual_size():
        return ink(758, 136, 139, 63)

    def open_preview():
        time.sleep(0.5)
        desktop.click(1250, 30)
        time.sleep(0.45)
        desktop.click(1290, 185)
        desktop.wait("Word preview", lambda: desktop.window() != library)
        time.sleep(0.5)

    def close_preview():
        desktop.key("Escape")
        desktop.wait("preview closed", lambda: desktop.window() == library)

    library = desktop.window()
    open_preview()
    desktop.wait("first sheet", first)
    # The page image may be visible a frame before the number input can
    # receive keys. Wait for the actual preselected number, not a fixed delay.
    desktop.copy("pending")
    desktop.key("ctrl+g")

    def selected_page():
        desktop.key("ctrl+c")
        return desktop.clipboard() == "1"

    desktop.wait("current page selected in number input", selected_page)
    desktop.key("3", "Return")
    desktop.wait("page number jump", third)
    desktop.key("Page_Up")
    desktop.wait("up one sheet", second)
    desktop.key("Page_Down")
    desktop.wait("down one sheet", third)
    preview = desktop.window()
    xdo("mousemove", "--window", preview, "250", "255")
    xdo("click", "--repeat", "4", "5")
    desktop.wait("scroll the page", lambda: not third())
    xdo("click", "--repeat", "4", "4")
    desktop.wait("return to the same line", third)
    desktop.key("ctrl+0")
    desktop.wait("actual size", third_at_actual_size)
    close_preview()
    open_preview()
    desktop.wait("remember page and zoom", third_at_actual_size)
    desktop.click(1529, 873)
    desktop.wait("fit width", third)
    saved = path.with_name("shorter.docx")
    saved.write_bytes(original)
    # Simulate an atomic save on a filesystem with no event delivery and a
    # coarse clock. Pad only the ZIP comment so the original XML stays intact.
    meta = path.stat()
    with ZipFile(saved, "a") as archive:
        archive.comment = b" " * (meta.st_size - len(original))
    os.utime(saved, ns=(meta.st_atime_ns, meta.st_mtime_ns))
    saved.replace(path)
    if (path.stat().st_size, path.stat().st_mtime_ns) != (
        meta.st_size,
        meta.st_mtime_ns,
    ):
        raise AssertionError(
            "Replacement must preserve both size and modification time"
        )
    desktop.wait("shorter revision returns to first sheet", first)
    close_preview()
