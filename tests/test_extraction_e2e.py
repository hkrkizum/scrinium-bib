"""AT-03 / AT-05: find a PDF-only phrase and trace a numeric cell to its source."""

import hashlib
import json
import os
import sqlite3
from contextlib import closing
from unittest.mock import patch

from test_distribution import assemble_pdf

PHRASE = "120 participants"


def stream(data):
    return b"<< /Length %d >>\nstream\n%s\nendstream" % (len(data), data)


def study(phrase=PHRASE):
    # Only page five has a magenta mark beside the sentence. The surrounding
    # words let us detect off-by-one errors in the persisted selection.
    pages = [
        "Introduction",
        "Background",
        "Protocol",
        "Methods",
        f"Enrolled {phrase} today.",
    ]
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Count 5 /Kids [4 0 R 6 0 R 8 0 R 10 0 R 12 0 R] >>",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    for page, text in enumerate(pages, 1):
        mark = b"1 0 1 rg 25 264 20 20 re f " if page == 5 else b""
        content = mark + b"0 g BT /F 20 Tf 60 265 Td (%s) Tj ET" % text.encode("ascii")
        objects.extend(
            (
                b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 540 380] "
                b"/Contents %d 0 R /Resources << /Font << /F 3 0 R >> >> >>"
                % (len(objects) + 2),
                stream(content),
            )
        )
    return assemble_pdf(objects)


def scan():
    return assemble_pdf(
        [
            b"<< /Type /Catalog /Pages 2 0 R >>",
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
            (
                b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 240] "
                b"/Contents 4 0 R /Resources << /XObject << /Scan 5 0 R >> >> >>"
            ),
            stream(b"q 180 0 0 180 30 30 cm /Scan Do Q"),
            (
                b"<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 "
                b"/ColorSpace /DeviceRGB /Length 3 >>\nstream\nXYZ\nendstream"
            ),
        ]
    )


def prepare(library, path):
    # Reuse the real Meta-analysis project, but keep its original values and
    # the later backup and restore tests isolated from the linked fixtures.
    with (
        closing(sqlite3.connect(library.as_uri() + "?mode=ro", uri=True)) as source,
        closing(sqlite3.connect(path)) as db,
        db,
    ):
        source.backup(db)
        db.execute("PRAGMA foreign_keys=ON")
        db.execute(
            "DELETE FROM research_cells WHERE field_id IN (SELECT id FROM research_fields WHERE position=3)"
        )
        for role, name, data in [
            ("main", "trial.pdf", study()),
            ("supplement", "scan.pdf", scan()),
            ("other", "lost.pdf", b""),
        ]:
            pdf = path.parent / name
            if data:
                pdf.write_bytes(data)
            db.execute(
                "INSERT INTO attachments(work_id,role,mode,name,path,sha256) "
                "SELECT id,?,'external',?,?,? FROM works WHERE title='boreal'",
                (role, name, str(pdf), hashlib.sha256(data).hexdigest()),
            )
    return path.parent / "trial.pdf"


def indexed(db):
    coverage = db.execute(
        """SELECT a.name, i.state, i.pages, i.blank_pages
           FROM attachments a LEFT JOIN pdf_index i ON i.attachment_id=a.id
           ORDER BY a.name"""
    ).fetchall()
    hits = db.execute(
        """SELECT a.name, p.page FROM pdf_pages p
           JOIN attachments a ON a.id=p.attachment_id WHERE instr(p.raw, ?) > 0""",
        (PHRASE,),
    ).fetchall()
    return coverage == [
        ("lost.pdf", None, None, None),
        ("scan.pdf", "blank", 1, 1),
        ("trial.pdf", "ready", 5, 0),
    ] and hits == [("trial.pdf", 5)]


def saved(db):
    rows = db.execute(
        """SELECT w.title, f.position, f.kind, c.state, c.raw, a.name,
                  e.digest, e.page, e.printed, e.start, e.stop, e.quote, e.bounds
           FROM research_evidence e
           JOIN research_cells c USING(project_id, token, field_id)
           JOIN research_fields f ON f.project_id=e.project_id AND f.id=e.field_id
           JOIN citation_ids i ON i.token=e.token
           JOIN works w ON w.id=i.work_id
           JOIN attachments a ON a.id=e.attachment_id AND a.work_id=w.id"""
    ).fetchall()
    if len(rows) != 1 or not rows[0][-1]:
        return False
    left, top, right, bottom = json.loads(rows[0][-1])
    start = len("Enrolled ")
    return (
        0.1 < left < right < 0.8
        and 0.14 < top < bottom < 0.4
        and rows[0][:-1]
        == (
            "boreal",
            3,
            "number",
            "value",
            "120",
            "trial.pdf",
            hashlib.sha256(study()).hexdigest(),
            5,
            "S3",
            start,
            start + len(PHRASE),
            PHRASE,
        )
    )


def exercise_extraction(parent):
    from test_library_e2e import Desktop

    folder = parent.db.parent / "extraction"
    folder.mkdir()
    with patch.dict(os.environ, SCRINIUM_CONFIG_DIR=str(folder / "settings")):
        desktop = Desktop(parent.binary)
        desktop.db = folder / "library.sqlite3"
        pdf = prepare(parent.db, desktop.db)
        with closing(sqlite3.connect(desktop.db.as_uri() + "?mode=ro", uri=True)) as db:
            exercise_pdf(desktop, db, pdf)


def exercise_pdf(desktop, db, pdf):
    def visible(name, x, y, width=48):
        desktop.wait(name, lambda: min(desktop.pixels(x, y, width, 12)) < 100)

    def project():
        visible("research sidebar entry", 64, 400)
        library = desktop.window()
        desktop.click(118, 405)
        desktop.wait("research window", lambda: desktop.window() != library)
        visible("meta-analysis project", 82, 154)
        return library

    def highlighted():
        # Only p5 has the magenta marker. Check the blue highlight in the
        # sentence and copy it via the real viewer to verify exact boundaries.
        desktop.wait(
            "page five", lambda: b"\xff\x00\xff" * 5 in desktop.pixels(180, 380, 16, 16)
        )

        def selected():
            area = desktop.pixels(435, 380, 170, 20)
            return (
                sum(b - r > 50 for r, b in zip(area[0::3], area[2::3], strict=True))
                > 200
            )

        desktop.wait("highlighted source", selected)
        desktop.copy("pending")
        desktop.click(1156, 129)
        desktop.wait("selected excerpt", lambda: desktop.clipboard() == PHRASE)

    def close_project(library):
        desktop.key("Escape")
        desktop.wait("library after extraction", lambda: desktop.window() == library)

    def open_sample(draft=None):
        visible("country in matrix", 417, 588)
        desktop.click(433, 414)
        visible("open PDF from sample size", 232, 286)
        if draft is not None:
            desktop.copy(draft)
            desktop.key("ctrl+a", "ctrl+v")
        desktop.click(271, 291)

    with desktop.start(path=desktop.db):
        library = project()
        desktop.click(96, 746)
        visible("PDF search form", 367, 58)
        desktop.copy(PHRASE)
        desktop.key("ctrl+v", "Return")
        desktop.wait("page five, image-only scan and broken link", lambda: indexed(db))
        visible("PDF-only result", 556, 330)
        desktop.click(498, 259)  # Attachment status
        visible("no text", 315, 379)
        visible("broken link", 315, 427)
        desktop.click(283, 259)
        visible("back to PDF result", 556, 330)
        desktop.click(442, 336)
        highlighted()
        desktop.click(49, 169)  # Use as value
        visible("pending quote", 1396, 150)
        desktop.click(1320, 438)  # Sample size
        visible("sample size candidate", 1277, 194)
        desktop.copy("pending")
        desktop.click(1325, 196)
        desktop.key("ctrl+a", "ctrl+c")
        desktop.wait("proposed sample size", lambda: desktop.clipboard() == "120")
        if (
            db.execute("SELECT 1 FROM research_evidence").fetchone()
            or db.execute("SELECT 1 FROM research_cells WHERE raw='120'").fetchone()
        ):
            raise AssertionError("An unconfirmed value was saved")
        desktop.click(1300, 270)
        desktop.type("S3")  # Printed label, independent of physical page
        desktop.click(1289, 305)
        desktop.wait("confirmed value and page evidence", lambda: saved(db))
        visible("confirmed source link", 1362, 375)
        desktop.key("Escape")
        visible("return to PDF-only result", 556, 330)
        desktop.key("Escape")
        visible("new sample size in table", 1290, 228)
        close_project(library)
    print("PDF coverage, page jump and extraction passed")

    with desktop.start(path=desktop.db):
        library = project()
        desktop.click(346, 96)  # Matrix
        open_sample("121")
        highlighted()
        desktop.key("Escape")
        visible("original sample editor", 232, 286)
        desktop.copy("pending")
        desktop.click(256, 202)
        desktop.key("ctrl+a", "ctrl+c")
        desktop.wait(
            "uncommitted sample survives PDF", lambda: desktop.clipboard() == "121"
        )
        if not saved(db):
            raise AssertionError(
                "Visiting the PDF committed or discarded an observation"
            )
        desktop.key("Escape")
        visible("matrix after reading", 417, 588)
        pdf.write_bytes(study("180 participants"))
        open_sample()
        desktop.wait(
            "source needs review", lambda: desktop.error_visible(1250, 330, 320, 45)
        )
        if not saved(db):
            raise AssertionError("PDF replacement changed the saved value or source")
        desktop.key("Escape")
        visible("source editor after PDF replacement", 232, 286)
        desktop.key("Escape")
        visible("matrix after source change", 417, 588)
        close_project(library)
    print("Reopened extraction and changed PDF passed")
