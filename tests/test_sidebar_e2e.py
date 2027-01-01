"""Check sidebar sections, label actions and the same tag on the icon rail."""

import sqlite3
import tomllib
from contextlib import closing


def exercise_sidebar(desktop):
    def dark(x, y, w, h):
        return min(desktop.pixels(x, y, w, h)) < 100

    def create_tag(name, row_y):
        desktop.right_click(89, 101)  # All works
        desktop.wait("create tag menu", lambda: dark(108, 176, 70, 10))
        desktop.click(142, 181)
        desktop.wait("new tag form", lambda: dark(57, 837, 14, 8))
        desktop.type(name)
        desktop.click(80, 846)
        # The old Projects "+" can occupy the future pencil position while
        # the saved tags are reloading. Wait for the new tag icon as well.
        desktop.wait(
            "tag icon and pencil button",
            lambda: dark(19, row_y - 7, 16, 8) and dark(188, row_y - 7, 22, 21),
        )

    def edit_first_from_rail():
        desktop.click(21, 846)
        # The expanded Saved Views icon overlaps the top of the first rail
        # tag. Wait for its text to disappear and the tag itself to paint.
        desktop.wait(
            "tag icon on rail",
            lambda: not dark(48, 177, 56, 12) and dark(14, 191, 17, 10),
        )
        desktop.right_click(24, 198)
        desktop.wait("rename on rail menu", lambda: dark(38, 256, 66, 12))
        desktop.click(67, 262)
        desktop.wait("reopened rename form", lambda: dark(57, 837, 14, 8))

    def saved_order():
        path = desktop.db.with_name("library.toml")
        return tomllib.loads(path.read_text(encoding="utf-8"))["list"].get("tag_order")

    def fold_sections():
        # Track the pencil beside the tag and the + beside its heading.
        # Folding the empty collection section must move the tag heading up
        # without expanding tags or changing the list's current selection.
        desktop.click(58, 316)
        desktop.wait("tag folded", lambda: not dark(188, 344, 22, 21))
        desktop.click(72, 231)
        desktop.wait(
            "both groups folded",
            lambda: dark(188, 270, 22, 14) and not dark(188, 308, 22, 21),
        )
        desktop.click(72, 231)
        desktop.wait(
            "only collections open",
            lambda: dark(188, 308, 22, 16) and not dark(188, 344, 22, 21),
        )
        desktop.click(198, 316)
        desktop.wait(
            "add action opens the tag group and its form",
            lambda: dark(19, 344, 16, 8) and dark(57, 837, 14, 8),
        )
        desktop.click(182, 846)
        desktop.wait("tag form dismissed", lambda: dark(188, 344, 22, 21))

    with (
        desktop.start(path=desktop.db),
        closing(sqlite3.connect(desktop.db.as_uri() + "?mode=ro", uri=True)) as db,
    ):
        desktop.wait("first work", lambda: dark(500, 255, 42, 17))
        create_tag("focus", 351)
        fold_sections()

        desktop.click(286, 265)  # Check only the first work
        desktop.wait("checked", lambda: dark(280, 258, 8, 8))
        desktop.right_click(82, 353)
        desktop.wait("assign tag menu", lambda: dark(94, 482, 124, 10))
        desktop.click(156, 486)

        def assigned(name):
            sql = """SELECT w.citation_key FROM work_labels wl
                     JOIN labels l ON wl.label_id = l.id
                     JOIN works w ON wl.work_id = w.id
                     WHERE l.kind = 'tag' AND l.name = ?"""
            return db.execute(sql, (name,)).fetchall() == [("ridge",)]

        desktop.wait("checked work assigned to tag", lambda: assigned("focus"))
        desktop.wait("selection cleared", lambda: dark(188, 344, 22, 21))
        edit_first_from_rail()
        desktop.key("ctrl+a")
        desktop.type("review")
        desktop.click(80, 846)
        desktop.wait("renamed tag keeps assignment", lambda: assigned("review"))
        desktop.wait("rename complete", lambda: dark(188, 344, 22, 21))
        print("Sidebar create, assign and rail rename context menus passed")

        create_tag("zebra", 391)
        tags = dict(db.execute("SELECT name, id FROM labels WHERE kind = 'tag'"))
        desktop.right_click(82, 353)
        desktop.wait("move to bottom menu", lambda: dark(94, 629, 90, 12))
        desktop.click(135, 635)
        expected = [tags["zebra"], tags["review"]]
        desktop.wait("custom tag order saved", lambda: saved_order() == expected)

    with desktop.start(path=desktop.db):
        desktop.wait("tags reloaded", lambda: dark(188, 384, 22, 21))
        edit_first_from_rail()
        desktop.copy("pending")
        desktop.key("ctrl+a", "ctrl+c")
        desktop.wait("ordered tag on rail", lambda: desktop.clipboard() == "zebra")
        desktop.click(182, 846)  # Cancel rename
        desktop.wait("sidebar expanded", lambda: dark(188, 384, 22, 21))
        desktop.right_click(82, 353)
        desktop.wait("reset to name order menu", lambda: dark(94, 657, 112, 12))
        desktop.click(135, 663)
        desktop.wait("cleared manual order", lambda: saved_order() is None)
        print("Sidebar order, restart, rail and name order reset passed")
