"""Save and reopen a dynamic named view in the native library."""

import tomllib


def open_panel(desktop):
    desktop.click(89, 181)
    desktop.wait(
        "saved views panel", lambda: min(desktop.pixels(446, 318, 75, 25)) < 100
    )


def pdf_active(desktop):
    return min(desktop.pixels(1113, 94, 5, 2)) < 40


def sort_titles(desktop, ridge, forest):
    def first(key):
        desktop.copy("pending")
        desktop.click(540, 265)
        desktop.key("ctrl+c")
        return desktop.clipboard() == key

    desktop.wait("registration order", lambda: first(ridge))
    desktop.click(1260, 31)
    desktop.wait(
        "toolbar key actions", lambda: min(desktop.pixels(1242, 381, 75, 12)) < 100
    )
    desktop.click(1260, 387)
    desktop.wait(
        "toolbar Quarto citation", lambda: desktop.clipboard() == f"[@{ridge}]"
    )
    desktop.right_click(540, 297)
    desktop.wait("row menu", lambda: min(desktop.pixels(551, 402, 68, 10)) < 100)
    desktop.click(610, 406)
    desktop.wait("right-clicked key", lambda: desktop.clipboard() == forest)
    desktop.key("ctrl+c")
    desktop.wait("selected key unchanged", lambda: desktop.clipboard() == ridge)
    desktop.wait("preview title", lambda: min(desktop.pixels(1222, 287, 46, 12)) < 100)
    desktop.right_click(1248, 292)
    desktop.wait("field menu", lambda: min(desktop.pixels(1261, 304, 102, 12)) < 100)
    desktop.click(1330, 310)
    desktop.wait("field value", lambda: desktop.clipboard() == "alpine")
    desktop.drag(1221, 1253, 292)
    # Glyph widths vary with the installed font. Compare both copy paths
    # with the same partial selection, not a fixed number of letters.
    desktop.key("ctrl+c")
    desktop.wait("partial title", lambda: desktop.clipboard() != "alpine")
    selected = desktop.clipboard()
    if not selected or selected not in "alpine":
        raise AssertionError("Expected a selection inside the title")
    desktop.copy("pending")
    desktop.right_click(1239, 292)
    desktop.wait("selection menu", lambda: min(desktop.pixels(1250, 340, 98, 10)) < 100)
    desktop.click(1322, 310)
    desktop.wait("selection only", lambda: desktop.clipboard() == selected)
    initial = desktop.pixels(355, 192, 125, 19)

    def title_width():
        path = desktop.db.with_name("library.toml")
        if not path.exists():
            return 0
        settings = tomllib.loads(path.read_text(encoding="utf-8"))
        columns = settings.get("list", {}).get("columns", [])
        return next((c["width"] for c in columns if c["name"] == "title"), 0)

    desktop.drag(649, 684, 232)
    desktop.wait("title width without sorting", lambda: title_width() == 189)
    if desktop.pixels(355, 192, 125, 19) != initial:
        raise AssertionError("Resizing a heading changed the active sort")
    desktop.click(528, 233)
    desktop.wait("title order", lambda: desktop.pixels(355, 192, 125, 19) != initial)
    desktop.click(528, 233)
    desktop.wait("descending title", lambda: first(forest))
    desktop.key("ctrl+0")
    desktop.wait("reset order", lambda: first(ridge))

    # Both works have no year. The second rule must decide the tie.
    desktop.click(377, 233)
    desktop.shift_click(528, 233)
    desktop.shift_click(528, 233)
    desktop.wait("secondary descending title", lambda: first(forest))
    desktop.right_click(528, 233)
    desktop.wait("heading menu", lambda: min(desktop.pixels(542, 452, 90, 10)) < 100)
    desktop.click(610, 457)
    desktop.wait("order editor", lambda: min(desktop.pixels(910, 553, 5, 10)) < 40)
    desktop.click(973, 442)  # Promote title above year
    desktop.click(806, 400)  # Reverse the first rule
    desktop.click(923, 558)
    desktop.wait("promoted ascending title", lambda: first(ridge))
    desktop.key("ctrl+0")
    desktop.wait(
        "registration menu", lambda: desktop.pixels(355, 192, 125, 19) == initial
    )
    print("Row copy, heading menu, priority change and keyboard reset passed")


def save_view(desktop, title):
    path = desktop.db.with_name("library.toml")

    def saved():
        if not path.is_file():
            return False
        return (
            tomllib.loads(path.read_text(encoding="utf-8"))
            .get("views", {})
            .get("Draft")
        )

    desktop.click(1118, 103)
    desktop.wait("PDF choices", lambda: min(desktop.pixels(1081, 210, 60, 12)) < 100)
    desktop.click(1118, 216)  # Without a PDF
    desktop.wait("PDF filter active", lambda: pdf_active(desktop))
    desktop.wait("matching title", lambda: min(desktop.pixels(500, 255, 42, 17)) < 100)
    desktop.click(377, 233)
    desktop.shift_click(528, 233)
    desktop.shift_click(528, 233)
    open_panel(desktop)
    desktop.click(887, 510)
    desktop.wait("name input", lambda: min(desktop.pixels(1023, 502, 6, 5)) < 40)
    desktop.type("Draft")
    desktop.click(1043, 510)
    desktop.wait("persisted view", saved)
    filters = saved()["filters"]
    if (
        filters["term"] != title
        or filters["field"] != "title"
        or filters["pdf"] != "without"
        or filters["sort"] != "column_year_descending,column_title_descending"
    ):
        raise AssertionError("Unexpected saved view filters")
    desktop.key("Escape")


def reopen_view(desktop, first, expected):
    def copy_top():
        desktop.key("ctrl+f", "Down", "ctrl+c")
        return desktop.clipboard()

    desktop.copy("unselected")
    desktop.wait("unfiltered library", lambda: copy_top() == first)
    if pdf_active(desktop):
        raise AssertionError("The saved view should not be active yet")
    open_panel(desktop)
    desktop.click(494, 510)
    desktop.wait("saved name menu", lambda: min(desktop.pixels(459, 534, 68, 20)) < 100)
    desktop.click(490, 545)
    desktop.wait("selected view", lambda: min(desktop.pixels(940, 596, 8, 5)) < 40)
    desktop.click(984, 605)
    desktop.wait("restored PDF filter", lambda: pdf_active(desktop))
    desktop.wait("restored view after restart", lambda: copy_top() == expected)
    print("Saved view, restart and filtered first result passed")
