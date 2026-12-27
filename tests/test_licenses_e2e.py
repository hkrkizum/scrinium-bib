"""Browse and copy the embedded notices without leaving the library."""

from pathlib import Path


def exercise_licenses(desktop):
    root = Path(__file__).resolve().parents[1]
    app = (root / "LICENSE").read_text(encoding="utf-8")
    csl = (root / "crates/reference-citation/assets/NOTICE.txt").read_text(
        encoding="utf-8"
    )

    def dark(x, y, width, height):
        return min(desktop.pixels(x, y, width, height)) < 100

    def copy_notice(text):
        desktop.copy("pending")
        desktop.click(1245, 196)
        return desktop.clipboard() == text

    def copy_font_license():
        desktop.copy("pending")
        desktop.click(1245, 196)
        text = desktop.clipboard()
        return (
            "Foxit Software Inc." in text and "Copyright 2014 PDFium Authors." in text
        )

    def select_and_copy(text):
        desktop.copy("pending")
        desktop.click(803, 370)
        desktop.key("ctrl+a", "ctrl+c")
        return desktop.clipboard() == text

    with desktop.start(path=desktop.db):
        header = desktop.pixels(698, 30, 4, 4)
        desktop.click(265, 31)
        desktop.wait("license menu", lambda: dark(246, 122, 102, 12))
        desktop.click(290, 128)
        desktop.wait("complete application license", lambda: copy_notice(app))
        desktop.click(440, 272)
        desktop.wait("selectable citation notices", lambda: select_and_copy(csl))
        desktop.click(440, 241)
        desktop.wait("reselected application license", lambda: copy_notice(app))
        desktop.click(450, 196)
        desktop.type("cSl")
        desktop.wait("filtered citation notices", lambda: copy_notice(csl))
        desktop.click(450, 196)
        desktop.key("ctrl+a")
        desktop.type("foxit")
        desktop.wait("embedded PDF font credits", copy_font_license)
        desktop.key("Escape")
        desktop.wait("closed licenses", lambda: desktop.pixels(698, 30, 4, 4) == header)
        print("Application license, citation and embedded PDF font notices passed")
