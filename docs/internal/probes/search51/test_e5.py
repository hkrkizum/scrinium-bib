"""Validation and grouping for optional E5. No model dependency here."""

import tempfile
import unittest
from pathlib import Path

from e5 import fuse, verified


class OptionalProbe(unittest.TestCase):
    def test_refuse_unverified_bytes(self):
        with tempfile.TemporaryDirectory() as folder:
            candidate = Path(folder) / "tokenizer.json"
            candidate.write_text("bad")
            with self.assertRaises(ValueError):
                verified(candidate)

    def test_fusion_combines_work_ranks_with_different_pages(self):
        lexical = [(1, 1), (2, 0)]
        dense = [(3, 0), (2, 2)]
        self.assertEqual(fuse(lexical, dense), [(2, 0), (1, 1), (3, 0)])
        self.assertEqual(fuse([], dense), dense)
        self.assertEqual(fuse(lexical, [(2, 2)]), [(2, 2), (1, 1)])


if __name__ == "__main__":
    unittest.main()
