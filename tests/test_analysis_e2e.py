"""Explore real reports without allowing suggestions to mutate review data."""

import hashlib
import json
import math
import os
import sqlite3
from contextlib import closing
from unittest.mock import patch

# The research window fills the 1600 x 890 desktop in both private displays.
TAB_Y = 127
COPY = (260, 159)
NETWORK_X = 347
MAP_X = 442
THEMES_X = 530
DUPLICATES_X = 610
PRIORITY_X = 697


def prepare(library, path):
    from test_extraction_e2e import scan

    # Work on a private copy. Keep boreal's inclusion, custom values and ID.
    with (
        closing(sqlite3.connect(library.as_uri() + "?mode=ro", uri=True)) as src,
        closing(sqlite3.connect(path)) as db,
        db,
    ):
        src.backup(db)
        db.execute("PRAGMA foreign_keys=ON")
        db.execute(
            "INSERT INTO works(citation_key,kind,title) VALUES "
            "('hill','article-journal','Boreal!')"
        )
        db.execute(
            "INSERT INTO work_details(work_id,abstract_text) "
            "SELECT id,'Forest recovery' FROM works WHERE title='Boreal!'"
        )
        for title, action, note in [
            ("alpine", "join", ""),
            ("alpine", "exclude", "Mountain habitat"),
            ("Boreal!", "join", ""),
        ]:
            db.execute(
                "INSERT INTO research_events(project_id,token,action,note) "
                "SELECT p.id,i.token,?,? FROM research_projects p "
                "CROSS JOIN works w JOIN citation_ids i ON w.id=i.work_id "
                "WHERE p.name='Lakes' AND w.title=?",
                (action, note, title),
            )
        db.execute("UPDATE works SET doi='10.1234/b' WHERE title='boreal'")
        db.execute(
            "INSERT INTO work_metadata(work_id,position,name,value) "
            "SELECT id,0,'cited-doi','10.1234/b' FROM works WHERE title='alpine'"
        )
        db.execute(
            "INSERT INTO authors(work_id,position,family,given_name) "
            "SELECT id,0,'Wood','Robin' FROM works WHERE title IN ('alpine','boreal')"
        )
        db.execute(
            "INSERT INTO authors(work_id,position,family,given_name) "
            "SELECT id,1,'Snow','Chris' FROM works WHERE title='alpine'"
        )
        # Use title order instead of randomly generated report IDs. A single
        # dense square in card three identifies the rendered PDF thumbnail.
        layout = json.loads(
            db.execute(
                "SELECT layout FROM research_views WHERE kind='table'"
            ).fetchone()[0]
        )
        layout["sort"] = [[0, False]]
        db.execute(
            "UPDATE research_views SET layout=? WHERE kind='table'",
            (json.dumps(layout),),
        )
        pdf = path.parent / "scan.pdf"
        data = scan()
        pdf.write_bytes(data)
        db.execute(
            "INSERT INTO attachments(work_id,role,mode,name,path,sha256) "
            "SELECT id,'main','external','scan.pdf',?,? FROM works WHERE title='boreal'",
            (str(pdf), hashlib.sha256(data).hexdigest()),
        )


def exercise_analysis(parent):
    from test_library_e2e import Desktop

    folder = parent.db.parent / "research-analysis"
    folder.mkdir()
    with patch.dict(os.environ, SCRINIUM_CONFIG_DIR=str(folder / "settings")):
        d = Desktop(parent.binary)
        d.db = folder / "library.sqlite3"
        prepare(parent.db, d.db)
        with (
            d.start(path=d.db),
            closing(sqlite3.connect(d.db.as_uri() + "?mode=ro", uri=True)) as db,
        ):
            _check(d, db)


def _check(d, db):
    from test_research_e2e import decisions, values

    def snapshot():
        return (
            decisions(db),
            values(db),
            db.execute("SELECT * FROM review_decisions ORDER BY id").fetchall(),
            db.execute(
                "SELECT work_id,token FROM citation_ids ORDER BY work_id"
            ).fetchall(),
            db.execute("SELECT id,title FROM works ORDER BY id").fetchall(),
            db.execute("SELECT * FROM trash").fetchall(),
        )

    def export(tab_x, header):
        # A new analysis is asynchronous. A previous table cannot satisfy a
        # wait for a different header. Only repeat the read-only copy action.
        d.copy("pending")
        d.click(tab_x, TAB_Y)

        def copied():
            d.click(*COPY)
            return d.clipboard().startswith(header + "\n")

        d.wait("copy " + header, copied)
        return [line.split("\t") for line in d.clipboard().splitlines()[1:]]

    def thumbnail():
        data = d.pixels(850, 240, 144, 132)
        return sum(75 < r < 105 for r in data[::3]) > 5000

    library = d.window()
    d.wait("research sidebar", lambda: min(d.pixels(64, 400, 48, 12)) < 100)
    before = snapshot()
    d.click(118, 405)
    d.wait("research window", lambda: d.window() != library)
    d.wait("project reports", lambda: min(d.pixels(227, 228, 48, 12)) < 100)
    d.click(90, 741)
    d.wait("gallery PDF thumbnail", thumbnail)

    edges = export(NETWORK_X, "Relation\tFrom\tTo\tSource")
    citations = [edge for edge in edges if edge[0] == "Citation"]
    if (
        len(citations) != 1
        or citations[0][1:3] != ["alpine", "boreal"]
        or "10.1234/b" not in citations[0][3]
        or not any(row[0] == "SharedAuthor" and "Wood" in row[3] for row in edges)
    ):
        raise AssertionError("Network lost the citation direction or byline evidence")
    points = export(MAP_X, "Title\tPC1\tPC2\tGroup\tRegion")
    coordinates = {(float(row[1]), float(row[2])) for row in points}
    if (
        sorted(row[0] for row in points) != ["Boreal!", "alpine", "boreal"]
        or len(coordinates) < 2
        or not all(math.isfinite(v) for pair in coordinates for v in pair)
    ):
        raise AssertionError("Invalid report map")
    pairs = export(DUPLICATES_X, "Left\tRight\tEvidence\tLeft ID\tRight ID")
    if len(pairs) != 1 or set(pairs[0][:2]) != {"boreal", "Boreal!"} or not pairs[0][2]:
        raise AssertionError("Expected one possible duplicate with evidence")
    if not pairs[0][3] or not pairs[0][4] or pairs[0][3] == pairs[0][4]:
        raise AssertionError("Potential duplicates must retain separate paper IDs")
    ranked = export(PRIORITY_X, "Title\tPriority")
    if (
        len(ranked) != 1
        or ranked[0][0] != "Boreal!"
        or not math.isfinite(float(ranked[0][1]))
    ):
        raise AssertionError("Only the unreviewed paper should receive priority")

    if snapshot() != before:
        raise AssertionError(
            "Exploration changed papers, decisions or extracted values"
        )
    # Inspect a suggestion before saving. It must leave the project intact
    # until a human names the theme and confirms the members.
    d.click(THEMES_X, TAB_Y)
    d.wait("suggestions", lambda: min(d.pixels(386, 249, 42, 12)) < 100)
    d.click(316, 255)
    d.wait("name selected group", lambda: min(d.pixels(251, 279, 48, 14)) < 100)
    d.click(262, 288)
    d.wait("theme form", lambda: min(d.pixels(442, 156, 63, 14)) < 100)
    d.copy("Habitat")
    d.key("ctrl+v")
    d.wait("theme label", lambda: min(d.pixels(230, 120, 48, 14)) < 100)
    if snapshot() != before:
        raise AssertionError("The suggestion was applied without confirmation")
    d.click(252, 261)
    d.wait("theme assignment", lambda: len(values(db)) == len(before[1]) + 1)
    added = [row for row in values(db) if row not in before[1]]
    if len(added) != 1 or added[0][3:] != ("text", "value", "Habitat"):
        raise AssertionError("Expected exactly one confirmed theme")
    after = snapshot()
    if before[0] != after[0] or before[2:] != after[2:]:
        raise AssertionError("Saving a theme changed unrelated research data")
    d.wait("themes after save", lambda: min(d.pixels(386, 249, 42, 12)) < 100)
    d.key("Escape")
    d.wait("original table", lambda: min(d.pixels(230, 228, 48, 12)) < 100)
    d.key("Escape")
    d.wait("return to library", lambda: d.window() == library)
    print("Gallery, network, map, duplicates, priorities and theme approval passed")
