"""Offline tests for deterministic selection, metadata checks, and page handling."""

import sqlite3
import unittest

from corpus import allowed, page_text, ranking, save, schema


class CorpusTests(unittest.TestCase):
    def test_rank_reproducible_without_duplicates(self):
        ids = ["PMC123", "PMC789", "PMC123", "PMC345"]
        self.assertEqual(ranking(ids, "psychiatry"), ranking(ids[::-1], "psychiatry"))
        self.assertEqual(set(ids), set(ranking(ids, "psychiatry")))
        self.assertEqual(3, len(ranking(ids, "psychiatry")))

    def test_pdf_must_agree_with_catalog_and_license(self):
        row = {
            "pmcid": "PMC111",
            "version": 1,
            "doi": "10.1234/PAPER",
            "is_pmc_openaccess": True,
            "license_code": "CC BY",
            "is_retracted": False,
            "pdf_url": "s3://pmc-oa-opendata/PMC111.1/PMC111.1.pdf?md5=" + "f" * 32,
        }
        self.assertTrue(allowed(row, "PMC111", "10.1234/paper"))
        for key, value in [
            ("license_code", "CC BY-NC"),
            ("pmcid", "PMC222"),
            ("doi", "10.1234/mixed"),
            ("is_pmc_openaccess", False),
            ("is_retracted", True),
            ("pdf_url", None),
        ]:
            self.assertFalse(allowed({**row, key: value}, "PMC111", "10.1234/paper"))

    def test_empty_page_retains_its_place(self):
        self.assertEqual(
            ["page one", "", "page three"], page_text("page one\f\fpage three\f")
        )
        self.assertEqual(["single"], page_text("single"))

    def test_save_enforces_global_identity(self):
        db = sqlite3.connect(":memory:")
        schema(db)
        row = {
            "id": 1,
            "field": "psychiatry",
            "title": "X",
            "abstract": "A",
            "path": "pdf/file.pdf",
            "doi": "10.1234/example",
            "pmcid": "PMC111",
            "license": "CC BY",
            "sha256": "9" * 64,
            "source": "https://example.org",
            "keywords": "[]",
            "mesh": "[]",
            "authors": "X",
            "journal": "Test",
            "published": "2024-01-23",
            "pmid": "123",
            "bytes": 1,
            "page_count": 2,
            "rank": 1,
        }
        save(db, row, ["one", "two"])
        with self.assertRaises(sqlite3.IntegrityError):
            save(
                db,
                {
                    **row,
                    "id": 2,
                    "pmcid": "PMC222",
                    "path": "pdf/new.pdf",
                    "rank": 2,
                    "sha256": "0" * 64,
                },
                ["a", "b"],
            )
        self.assertEqual(
            [(1, 1, "one"), (1, 2, "two")], db.execute("select * from pages").fetchall()
        )
        self.assertEqual(
            [("psychiatry", 1, "PMC111", "accepted")],
            db.execute("SELECT * FROM attempts").fetchall(),
        )
        db.close()

    def test_content_digest_checked_before_extraction(self):
        from verify import check_pdf

        data = b"%PDF-1.3\n%%EOF"
        row = {"bytes": len(data), "sha256": "1" * 64}
        with self.assertRaisesRegex(ValueError, "digest mismatch"):
            check_pdf(data, row)

    def test_snapshot_locks_paper_identity_and_content(self):
        from corpus import match_sample

        row = {
            "id": 1,
            "field": "exercise",
            "rank": 2,
            "pmcid": "PMC123",
            "sha256": "0" * 64,
        }
        match_sample(row, {k: str(v) for k, v in row.items()})
        for key in row:
            with self.assertRaisesRegex(ValueError, "snapshot mismatch"):
                match_sample(row, {**row, key: "invalid"})

    def test_pinned_sample_checks_rank_id_and_input_digest(self):
        from corpus import input_digest, read_sample

        item = {
            "id": "1",
            "field": "psychiatry",
            "rank": "1",
            "pmcid": "PMC111",
            "sha256": "f" * 64,
            "input_sha256": input_digest(
                {"title": "T", "abstract": "A", "keywords": "[]", "mesh": "[]"}
            ),
        }
        with self.assertRaisesRegex(ValueError, "sample size"):
            read_sample([item])
        with self.assertRaisesRegex(ValueError, "sample rank"):
            read_sample([item, {**item, "id": "2", "pmcid": "PMC222"}])
        with self.assertRaisesRegex(ValueError, "sample id"):
            read_sample([{**item, "id": "2"}])
        with self.assertRaisesRegex(ValueError, "sample PMCID"):
            read_sample([{**item, "pmcid": "../../bad"}])

    def test_preserve_article_license_url_and_credit(self):
        from attribute import permission

        url = "https://creativecommons.org/licenses/by/4.0/"
        xml = f"""<article><front><article-meta><permissions>
        <copyright-statement>Authors 2024</copyright-statement>
        <license><license-p>See <ext-link href="{url}">license</ext-link>.</license-p></license>
        </permissions></article-meta></front></article>"""
        self.assertEqual(permission(xml), ("Authors 2024", url, "See license."))
        with self.assertRaisesRegex(ValueError, "license"):
            permission(xml.replace("/by/", "/by-nc/"))

    def test_aerobic_oxidation_alone_is_not_an_exercise_topic(self):
        from corpus import QUERIES

        self.assertNotIn("TITLE:aerobic", QUERIES["exercise"])
        self.assertIn("TITLE:exercise", QUERIES["exercise"])
