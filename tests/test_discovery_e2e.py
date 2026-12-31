"""AT-06/07: switch to BM25 offline and keep project decisions intact."""

import os
import sqlite3
from contextlib import closing
from unittest.mock import patch


def exercise_discovery(parent):
    from test_library_e2e import Desktop

    folder = parent.db.parent / "research-discovery"
    folder.mkdir()
    with patch.dict(os.environ, SCRINIUM_CONFIG_DIR=str(folder / "settings")):
        d = Desktop(parent.binary)
        d.db = folder / "library.sqlite3"
        with (
            closing(sqlite3.connect(parent.db.as_uri() + "?mode=ro", uri=True)) as src,
            closing(sqlite3.connect(d.db)) as target,
        ):
            src.backup(target)
        with (
            d.start(path=d.db),
            closing(sqlite3.connect(d.db.as_uri() + "?mode=ro", uri=True)) as db,
        ):
            _check(d, db)


def _check(d, db):
    from test_research_e2e import decisions, values

    def visible(label, x, y):
        d.wait(label, lambda: min(d.pixels(x, y, 48, 12)) < 100)

    def error():
        return d.error_visible(220, 830, 226, 53)

    def capture(scope):
        d.click(scope, 96)
        d.click(245, 195)
        d.wait(
            "BM25 search results",
            lambda: min(d.pixels(470, 222, 48, 12)) < 100 and not error(),
        )
        d.click(484, 229)

    before = decisions(db), values(db)
    visible("research sidebar", 64, 400)
    library = d.window()
    d.click(118, 405)
    d.wait("research window", lambda: d.window() != library)
    visible("included paper", 227, 228)
    d.click(90, 773)
    visible("search targets", 366, 58)
    d.click(327, 64)  # Bibliography
    d.click(305, 155)
    query = "alpine boreal"
    d.copy(query)
    d.key("ctrl+v")
    d.click(470, 195)  # Semantic
    d.click(245, 195)
    d.wait("missing model explained", error)

    # The library contains both reports. Only boreal belongs to Lakes.
    d.click(407, 195)  # BM25
    capture(269)  # Library
    d.wait("refuse to log outside-project results", error)
    if db.execute("SELECT count(*) FROM review_batches").fetchone() != (0,):
        raise AssertionError("An outside-project search was saved")
    capture(445)  # Project
    visible("captured project search", 349, 370)
    d.click(242, 65)
    sql = """SELECT b.query,b.target,b.method,b.model,w.title
             FROM review_batches b LEFT JOIN review_records r ON r.batch_id=b.id
             LEFT JOIN citation_ids i ON i.token=r.token LEFT JOIN works w ON w.id=i.work_id"""
    expected = [(query, "Bibliography / Project", "BM25", "None", "boreal")]
    d.wait(
        "only boreal in the BM25 log", lambda: db.execute(sql).fetchall() == expected
    )
    visible("sample size in the project table", 1290, 228)
    d.key("Escape")
    d.wait("return to library", lambda: d.window() == library)
    if (
        before != (decisions(db), values(db))
        or db.execute("SELECT 1 FROM review_decisions").fetchone()
    ):
        raise AssertionError("Searching changed decisions or extracted values")
    print("Offline BM25, library and project scope, and review isolation passed")
