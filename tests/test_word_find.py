"""Exercise the read-only preview's find bar in the Linux desktop test."""

import os
from unittest.mock import patch
from zipfile import ZIP_DEFLATED, ZipFile

from test_word_documents import MAIN
from test_word_drafts import open_draft_preview, write_draft


def saved_revision(path):
    """Remove Beta and put a unique long line beyond the first viewport."""
    saved = path.with_name("revision.docx")
    write_draft(
        saved,
        extra="<w:p><w:r><w:t>.</w:t></w:r></w:p>" * 90
        + "<w:p><w:r><w:t>Only the latest change reaches this far across the page.</w:t></w:r></w:p>",
    )
    with ZipFile(saved) as source:
        parts = {name: source.read(name) for name in source.namelist()}
    parts[MAIN] = parts[MAIN].replace(b"[[cite:Beta]]", b"[[cite:Alpha]]")
    with ZipFile(saved, "w", ZIP_DEFLATED) as target:
        for name, data in parts.items():
            target.writestr(name, data)
    saved.replace(path)


def exercise_find(desktop, root):
    path = root / "original.docx"
    original = path.read_bytes()
    try:
        with (
            patch.dict(os.environ, SCRINIUM_CONFIG_DIR=str(root / "config")),
            desktop.start(path=root / "library.sqlite3"),
        ):
            exercise_bar(desktop, path)
    finally:
        path.write_bytes(original)
    print("Word text search, key navigation, change tracking and unused keys passed")


def exercise_bar(desktop, path):
    def ink(x, y, w=92, h=21):
        return len(set(desktop.pixels(x, y, w, h))) > 16

    def yellow(x, y, w):
        pixels = desktop.pixels(x, y, w, 26)
        return (
            sum(
                r > 235 and g > 192 and b < 196
                for r, g, b in zip(pixels[::3], pixels[1::3], pixels[2::3], strict=True)
            )
            > 10
        )

    library = desktop.window()
    open_draft_preview(desktop, library)
    # The window precedes the asynchronous manuscript and its tab strip.
    desktop.wait(
        "formatted text before tab switch",
        lambda: ink(65, 8, 48, 24) and ink(185, 309, 175, 34),
    )
    desktop.click(90, 20)
    desktop.wait("body", lambda: ink(485, 111))
    desktop.key("ctrl+f")
    desktop.wait("find bar", lambda: ink(12, 72, 160))
    desktop.copy("first")
    desktop.key("ctrl+v", "Return")
    desktop.wait("selected text", lambda: yellow(485, 170, 36))
    desktop.copy("@Alpha")
    desktop.key("ctrl+a", "ctrl+v", "Return")
    desktop.wait("first key", lambda: yellow(526, 171, 28))
    desktop.key("Return")
    desktop.wait("repeated key", lambda: yellow(545, 230, 43))
    desktop.key("shift+Return")
    desktop.wait("previous key", lambda: yellow(526, 171, 28))
    desktop.key("Escape")
    desktop.wait("closed find bar", lambda: not ink(12, 72, 160))

    desktop.click(1544, 875)
    desktop.wait("pinned body", lambda: desktop.window() == library and ink(485, 209))
    desktop.key("ctrl+f")
    desktop.wait("find in tab", lambda: ink(12, 170, 160))
    desktop.key("Escape")
    desktop.wait("closed tab search", lambda: not ink(12, 170, 160))
    desktop.click(1550, 81)
    desktop.wait("detached body", lambda: desktop.window() != library and ink(485, 111))
    desktop.key("ctrl+f")
    desktop.wait("find after detach", lambda: ink(12, 72, 160))
    desktop.key("Escape")
    desktop.wait("closed detached search", lambda: not ink(12, 72, 160))

    desktop.click(539, 123)
    desktop.wait("citation details", lambda: ink(1307, 113, 165))
    desktop.click(1380, 155)
    desktop.wait("reverse lookup", lambda: yellow(526, 171, 28))
    desktop.click(134, 88)
    desktop.key("Escape")
    desktop.wait("bar hidden", lambda: not ink(12, 72, 160))
    saved_revision(path)
    desktop.wait("follow last edit", lambda: ink(700, 746, 100, 38))
    desktop.key("ctrl+f")
    desktop.wait("reopened find bar", lambda: ink(12, 72, 160))
    desktop.click(1550, 85)
    desktop.wait("unused key", lambda: ink(15, 111, 60))
    desktop.key("Escape")
    desktop.wait("unused list closed", lambda: not ink(15, 111, 60))
    desktop.key("Escape")
    desktop.wait("preview closed", lambda: desktop.window() == library)
