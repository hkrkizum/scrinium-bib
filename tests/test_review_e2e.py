"""Verify screening and the source log through a private research window."""

import os
import sqlite3
from contextlib import closing
from unittest.mock import patch
from xml.etree import ElementTree


def exercise_review(parent):
    from test_library_e2e import Desktop

    folder = parent.db.parent / "research-review"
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
            check_review(d, db)


def check_review(d, db):
    def visible(name, x, y, width=48):
        d.wait(name, lambda: min(d.pixels(x, y, width, 12)) < 100)

    def records():
        return db.execute(
            """SELECT source, query, duplicate FROM review_batches b
               JOIN review_records r ON r.batch_id=b.id ORDER BY b.id,r.ordinal"""
        ).fetchall()

    def decisions():
        return db.execute(
            "SELECT decision, reason, study FROM review_decisions ORDER BY id"
        ).fetchall()

    visible("research sidebar", 64, 400)
    library = d.window()
    d.click(118, 405)
    d.wait("research window", lambda: d.window() != library)
    visible("initial report", 227, 228)
    d.click(249, 234)
    visible("full-text decision", 330, 382)
    d.click(351, 388)
    d.wait(
        "full-text exclusion must have a reason",
        lambda: d.error_visible(220, 830, 226, 53),
    )
    if decisions():
        raise AssertionError("Missing exclusion reason was accepted")
    d.click(414, 388)
    first = [("unavailable", "", "")]
    d.wait("not retrieved", lambda: decisions() == first)
    visible("reopen report", 227, 228)
    d.click(249, 234)
    visible("reconsider decision", 330, 382)
    d.click(310, 312)
    d.copy("Study-01")
    d.key("ctrl+v")
    d.click(244, 388)
    d.wait(
        "retain prior decision",
        lambda: decisions() == first + [("include", "", "Study-01")],
    )
    visible("reviewed report", 227, 228)
    d.click(825, 30)
    visible("search log", 255, 60)
    d.click(261, 65)
    visible("new search", 910, 90)
    d.copy("Medline")
    d.key("ctrl+v")
    d.click(326, 190)
    d.copy("boreal")
    d.key("ctrl+v")
    d.click(250, 396)
    visible("one paper selected", 348, 430)
    d.click(322, 435)
    visible("duplicate occurrence", 404, 430, 28)
    d.click(245, 65)
    d.wait(
        "two source records",
        lambda: records() == [("Medline", "boreal", 0), ("Medline", "boreal", 1)],
    )
    visible("dashboard", 920, 25)
    d.click(940, 30)
    visible("view dashboard", 360, 60)
    d.click(420, 64)
    visible("flow diagram", 658, 60)
    d.click(550, 64)
    d.wait("tabular flow", lambda: d.clipboard().count("\t") > 30)
    counts = [int(line.split("\t")[-1]) for line in d.clipboard().splitlines()[1:]]
    if counts[:2] != [2, 1] or counts[-2:] != [1, 1]:
        raise AssertionError("Expected one study with two search records")
    d.click(650, 64)
    d.wait("SVG flow", lambda: "<svg" in d.clipboard())
    if not ElementTree.fromstring(d.clipboard()).tag.endswith("svg"):
        raise AssertionError("Expected a standalone flow diagram")
    d.click(302, 132)
    visible("duplicate record source", 406, 221)
    d.click(364, 154)
    visible("drill down to study", 239, 306)
    d.click(301, 312)
    d.key("ctrl+a", "ctrl+c")
    d.wait("restored study ID", lambda: d.clipboard() == "Study-01")
    d.key("Escape")
    visible("return to project", 227, 228)
    d.click(90, 773)
    visible("search scopes", 366, 58)
    d.click(327, 64)
    d.click(305, 155)
    d.copy("boreal")
    d.key("ctrl+v", "Return")
    visible("log search results", 405, 222)
    d.key("ctrl+a")
    d.copy("other")
    d.key("ctrl+v")
    d.click(420, 229)
    visible("captured search", 382, 122)
    d.click(242, 65)
    d.wait(
        "preserve executed query after editing search box",
        lambda: records()[-1] == ("Scrinium Bib", "boreal", 1),
    )
    visible("saved search", 227, 228)
    d.key("Escape")
    d.wait("return to library", lambda: d.window() == library)
    print("Screening, duplicate search records and PRISMA clipboard passed")
