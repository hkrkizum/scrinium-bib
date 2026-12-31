"""RP-03: edit repeated measurements and reviewer-defined risk judgments."""

import os
import sqlite3
from contextlib import closing
from unittest.mock import patch


def exercise_appraisal(parent):
    from test_library_e2e import Desktop

    folder = parent.db.parent / "appraisal"
    folder.mkdir()
    with patch.dict(os.environ, SCRINIUM_CONFIG_DIR=str(folder / "settings")):
        d = Desktop(parent.binary)
        d.db = folder / "library.sqlite3"
        # Reuse the screened Meta-analysis report without editing the shared DB.
        with (
            closing(sqlite3.connect(parent.db.as_uri() + "?mode=ro", uri=True)) as src,
            closing(sqlite3.connect(d.db)) as dest,
        ):
            src.backup(dest)
        with (
            d.start(path=d.db),
            closing(sqlite3.connect(d.db.as_uri() + "?mode=ro", uri=True)) as db,
        ):
            _exercise(d, db)


def _exercise(d, db):
    def visible(label, x, y, width=48):
        d.wait(label, lambda: min(d.pixels(x, y, width, 12)) < 100)

    def enter(i, value):
        d.click(256 + 685 * (i % 2), 203 + 67 * (i // 2))
        d.key("ctrl+a")
        d.type(value)

    def measures():
        return db.execute(
            "SELECT arm,timepoint,outcome,value,unit FROM research_appraisals "
            "WHERE arm IS NOT NULL ORDER BY id"
        ).fetchall()

    def bias():
        return db.execute(
            "SELECT method,version,target,domain,judgement,reason FROM research_appraisals "
            "WHERE method IS NOT NULL ORDER BY id"
        ).fetchall()

    library = d.window()
    visible("research sidebar", 64, 400)
    d.click(118, 405)
    d.wait("research window", lambda: d.window() != library)
    visible("included paper", 227, 228)
    d.click(249, 234)
    visible("full-text review", 607, 418)
    d.click(621, 425)
    visible("appraisals", 600, 98)
    d.click(258, 104)
    visible("estimate fields", 910, 232)
    measurement = ("Intervention", "Baseline", "Score", "0", "pts")
    for i, text in enumerate(measurement):
        enter(i, text)
    d.click(245, 435)
    d.wait("measurement saved", lambda: measures() == [measurement])
    visible("edit estimate", 295, 182)
    d.click(307, 187)
    visible("recorded estimate", 910, 232)
    enter(3, "12")
    d.click(246, 436)
    changed = (*measurement[:3], "12", "pts")
    d.wait("estimate corrected", lambda: measures() == [changed])
    visible("add risk", 360, 98)
    d.click(390, 104)
    visible("risk reason", 910, 299)
    risk = ("Local", "v2", "Score", "Missing", "Low", "Complete")
    for i, text in enumerate(risk):
        enter(i, text)
    d.click(246, 436)
    d.wait("risk saved", lambda: bias() == [risk])
    visible("saved risk", 238, 332)
    d.click(358, 188)
    visible("confirm delete", 233, 208)
    d.click(243, 215)
    d.wait("delete measurement", lambda: not measures())
    visible("remaining risk", 339, 182)
    if bias() != [risk]:
        raise AssertionError("Removing a measurement changed the risk judgment")
    d.key("Escape")
    visible("included paper after appraisal", 227, 228)
    d.key("Escape")
    d.wait("library after appraisal", lambda: d.window() == library)
    print("Report measurements, correction, risk and isolated deletion passed")
