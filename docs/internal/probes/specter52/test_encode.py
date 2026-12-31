import hashlib
import sqlite3
import tempfile
import unittest
from pathlib import Path

import encode


class InputTests(unittest.TestCase):
    def test_tampering_is_rejected_before_loading(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root)
            (path / "specter2_base").mkdir()
            (path / "specter2_base/config.json").write_bytes(b"invalid")
            with self.assertRaisesRegex(ValueError, "mismatch"):
                encode.verify(path, "specter2_base/config.json")

    def test_role_specific_inputs(self):
        paper = {"title": "ABC", "abstract": "DEF"}
        self.assertEqual(encode.document(paper, "document"), "ABC[SEP]DEF")
        self.assertEqual(encode.document(paper, "passage"), "passage: ABC DEF")
        self.assertEqual(encode.document(paper, "query"), "query: ABC DEF")
        self.assertEqual(encode.question("specter2", "abc"), "abc")
        self.assertEqual(encode.question("e5-int8", "abc"), "query: abc")
        with self.assertRaises(ValueError):
            encode.document(paper, "summary")

    def test_signed_source_includes_changed_abstract(self):
        self.assertNotEqual(encode.digest("ABC DEF"), encode.digest("ABC GHI"))
        self.assertEqual(
            encode.digest("ABC DEF"), hashlib.sha256(b"ABC DEF").hexdigest()
        )

    def test_database_keys_and_vector_size(self):
        with sqlite3.connect(":memory:") as db:
            encode.initialize(db)
            sample = (2, "specter2", "document", "PMC2", "0" * 64, 768, bytes(3072))
            sql = "INSERT INTO embeddings VALUES(?,?,?,?,?,?,?)"
            db.execute(sql, sample)
            with self.assertRaises(sqlite3.IntegrityError):
                db.execute(sql, sample)
            with self.assertRaises(sqlite3.IntegrityError):
                db.execute(sql, (3, *sample[1:-1], bytes(768)))

    def test_benchmark_quantile_without_interpolation(self):
        self.assertEqual(encode.stats(list(range(1, 21)))["p95"], 19)
        self.assertEqual(encode.stats([2, 1])["p50"], 1.5)

    def test_wrong_or_missing_adapter_is_fatal(self):
        from unittest.mock import Mock

        encoder = encode.Specter.__new__(encode.Specter)
        encoder.net = Mock()
        encoder.net.active_adapters.flatten.return_value = {"specter2"}
        encoder.select("document")
        with self.assertRaisesRegex(ValueError, "adapter"):
            encoder.select("short_en")
        encoder.net.active_adapters = None
        with self.assertRaisesRegex(ValueError, "adapter"):
            encoder.select("document")
