"""Research a checked paper in a project without editing the bibliography."""

import sqlite3
from contextlib import closing


def decisions(db):
    return db.execute(
        """SELECT p.name, w.title, e.action, e.note
           FROM research_events e JOIN research_projects p ON e.project_id=p.id
           JOIN citation_ids i ON i.token=e.token JOIN works w ON i.work_id=w.id
           ORDER BY e.seq"""
    ).fetchall()


def values(db):
    return db.execute(
        """SELECT p.name, w.title, f.position, f.kind, c.state, c.raw
           FROM research_cells c JOIN research_projects p ON c.project_id=p.id
           JOIN research_fields f ON c.field_id=f.id AND c.project_id=f.project_id
           JOIN citation_ids i ON i.token=c.token JOIN works w ON i.work_id=w.id
           ORDER BY f.position"""
    ).fetchall()


def exercise_research(desktop):
    # The Meta-analysis template stores sample size at index 3. Country is
    # the ninth field, added by the user after screening the second paper.
    joined = [("Lakes", "boreal", "join", "")]
    screened = [*joined, ("Lakes", "boreal", "include", "eligible")]
    observed = [("Lakes", "boreal", 3, "number", "value", "120")]
    extended = [*observed, ("Lakes", "boreal", 8, "text", "value", "Japan")]

    def visible(name, x, y, width=48):
        desktop.wait(name, lambda: min(desktop.pixels(x, y, width, 12)) < 100)

    def enter(text, y):
        desktop.copy(text)
        desktop.key("ctrl+v")
        visible("pasted " + text, 236, y)

    def save_cell(x, y, text):
        desktop.click(x, y)
        visible("cell editor", 367, 252)
        enter(text, 199)
        desktop.click(244, 257)

    def read_cell(name, x, y, expected="120"):
        visible(name, x, y)
        desktop.click(x + 8, y + 5)
        visible("open observed value", 367, 252)
        desktop.copy("pending")
        desktop.key("ctrl+a", "ctrl+c")
        desktop.wait(
            name + " shows " + expected, lambda: desktop.clipboard() == expected
        )
        desktop.key("Escape")
        visible(name, x, y)

    def open_project_window(check=False):
        visible("research sidebar entry", 64, 400)
        if check:
            visible("second reference", 500, 290, 80)
            desktop.click(286, 297)
            visible("checked second reference", 280, 290, 10)
        library = desktop.window()
        desktop.click(118, 405)
        desktop.wait("research window", lambda: desktop.window() != library)
        visible("new project button", 72, 58)
        return library

    def leave(library):
        desktop.key("Escape")
        desktop.wait("return to library", lambda: desktop.window() == library)

    with (
        desktop.start(path=desktop.db),
        closing(sqlite3.connect(desktop.db.as_uri() + "?mode=ro", uri=True)) as db,
    ):
        library = open_project_window(check=True)
        desktop.click(104, 66)
        visible("project templates", 804, 239)
        enter("Lakes", 94)
        desktop.click(319, 172)
        enter("Recovery", 166)
        desktop.click(840, 246)  # Meta-analysis
        visible("meta-analysis preview", 609, 275)
        # Deselect the offered paper and first create an empty project.
        desktop.click(260, 388)
        desktop.click(265, 317)
        desktop.wait(
            "meta-analysis project",
            lambda: (
                db.execute("SELECT name,objective FROM research_projects").fetchall()
                == [("Lakes", "Recovery")]
            ),
        )
        if decisions(db):
            raise AssertionError("Creation included an unchecked paper")
        if db.execute("SELECT kind FROM research_views ORDER BY id").fetchall() != [
            ("table",),
            ("board",),
            ("matrix",),
        ]:
            raise AssertionError("Missing a project view")
        visible("saved research project", 82, 154)
        desktop.click(335, 30)
        visible("confirm selection", 227, 138, 85)
        desktop.click(276, 69)
        desktop.wait("selected report joined", lambda: decisions(db) == joined)
        visible("unreviewed paper", 227, 228)
        desktop.click(249, 234)
        visible("decision buttons", 333, 205)
        desktop.click(350, 211)  # Exclude without a reason
        desktop.wait(
            "exclusion requires a reason",
            lambda: desktop.error_visible(220, 830, 226, 53),
        )
        if decisions(db) != joined:
            raise AssertionError("Exclusion without a reason was saved")
        enter("eligible", 166)
        desktop.click(244, 211)  # Include with a note
        desktop.wait("inclusion recorded", lambda: decisions(db) == screened)
        visible("included paper", 227, 228)
        save_cell(1310, 234, "120")
        desktop.wait("numeric sample size saved", lambda: values(db) == observed)
        visible("sample size in table", 1290, 228)
        # Keep the title bar in place and move only the sheet by 260 px.
        desktop.click(400, 126)
        desktop.wait(
            "table moves by one horizontal step",
            lambda: (
                min(desktop.pixels(1030, 228, 29, 12)) < 100
                and min(desktop.pixels(1290, 228, 29, 12)) >= 100
            ),
        )
        desktop.click(345, 126)
        visible("return to sample column", 1290, 228)
        desktop.click(284, 96)
        read_cell("Board", 235, 330)
        desktop.click(346, 96)
        read_cell("Matrix", 417, 408)

        desktop.click(432, 30)
        visible("field list", 324, 58)
        desktop.click(251, 65)
        visible("field types", 476, 133)
        enter("Country", 94)
        desktop.click(241, 389)
        desktop.wait(
            "custom field persisted",
            lambda: (
                db.execute(
                    "SELECT name,kind FROM research_fields WHERE position=8"
                ).fetchall()
                == [("Country", "text")]
            ),
        )
        visible("add a view", 489, 90)
        desktop.click(514, 95)
        visible("layout with custom field", 220, 674)
        enter("Report", 122)
        desktop.click(354, 65)
        desktop.click(244, 165)
        desktop.wait(
            "custom matrix persisted",
            lambda: (
                db.execute(
                    "SELECT kind FROM research_views WHERE name='Report'"
                ).fetchall()
                == [("matrix",)]
            ),
        )
        visible("custom row", 418, 588)
        save_cell(455, 594, "Japan")
        desktop.wait("country persisted", lambda: values(db) == extended)
        visible("country in matrix", 418, 588)
        leave(library)
        print("Research enrollment, validation and inclusion passed")

    with (
        desktop.start(path=desktop.db),
        closing(sqlite3.connect(desktop.db.as_uri() + "?mode=ro", uri=True)) as db,
    ):
        library = open_project_window()
        visible("persisted project", 82, 154)
        visible("restored table", 1290, 228)
        desktop.click(419, 96)
        read_cell("custom country", 418, 588, "Japan")
        read_cell("reopened Matrix", 417, 408)
        if decisions(db) != screened or values(db) != extended:
            raise AssertionError("Research decision or sample size changed on restart")
        leave(library)
    print("Research views and restart passed")
