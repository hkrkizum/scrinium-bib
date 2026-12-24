"""Check the same tag's context menu in the expanded and collapsed sidebar."""

import sqlite3
from contextlib import closing


def exercise_sidebar(desktop):
    def dark(x, y, w, h):
        return min(desktop.pixels(x, y, w, h)) < 100

    with (
        desktop.start(path=desktop.db),
        closing(sqlite3.connect(desktop.db.as_uri() + "?mode=ro", uri=True)) as db,
    ):
        desktop.wait("first work", lambda: dark(500, 255, 42, 17))
        desktop.right_click(89, 101)  # All works
        desktop.wait("create tag menu", lambda: dark(108, 176, 70, 10))
        desktop.click(142, 181)
        desktop.wait("new tag form", lambda: dark(112, 852, 14, 8))
        desktop.type("focus")
        desktop.click(143, 862)
        desktop.wait("tag pencil button", lambda: dark(188, 344, 22, 21))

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
        desktop.click(21, 29)
        desktop.wait("tag icon on rail", lambda: dark(12, 186, 18, 14))
        desktop.right_click(24, 198)
        desktop.wait("rename on rail menu", lambda: dark(38, 256, 66, 12))
        desktop.click(67, 262)
        desktop.wait("reopened rename form", lambda: dark(112, 852, 14, 8))
        desktop.key("ctrl+a")
        desktop.type("review")
        desktop.click(143, 862)
        desktop.wait("renamed tag keeps assignment", lambda: assigned("review"))
        desktop.wait("rename complete", lambda: dark(188, 344, 22, 21))
        print("Sidebar create, assign and rail rename context menus passed")
