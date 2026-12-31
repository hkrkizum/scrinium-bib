"""Checks for the proxy metrics, data split and input validation."""

import math
import struct
import unittest
from hashlib import sha256

from atlas import clustering, ranking, split, vector, verify_sample


class ProxyTest(unittest.TestCase):
    def test_clusters_ignore_numbering(self):
        self.assertEqual(
            clustering([1, 1, 2, 2], [8, 8, 4, 4]), {"purity": 1, "ari": 1}
        )
        self.assertEqual(
            clustering([1, 1, 2, 2], [4, 8, 4, 8]), {"purity": 0.5, "ari": -0.5}
        )

    def test_threshold_rounds_up_and_training_rows_are_hidden(self):
        groups = [0, 0, 1, 1, 0]
        metrics = ranking(groups, 0, "I....", ["-", "0.3", "0.5", "0.1", "0.2"])
        self.assertEqual(metrics["reviews_for_90pct"], 3)
        with self.assertRaises(ValueError):
            ranking(groups, 0, "I....", ["0.4", "0.3", "0.5", "0.1", "0.2"])
        with self.assertRaises(ValueError):
            ranking(groups, 0, "I....", ["-", "0.3", "nan", "0.1", "0.2"])

    def test_each_task_has_only_the_planned_examples(self):
        fields = [i % 3 for i in range(150)]
        tasks = split(fields)
        self.assertEqual(len(tasks), 15)
        for field, _, training in tasks:
            self.assertEqual(training.count("I"), 10)
            self.assertEqual(training.count("E"), 20)
            self.assertEqual(training.count("."), 120)
            self.assertTrue(
                all(fields[i] == field for i, k in enumerate(training) if k == "I")
            )

    def test_reject_edited_titles_even_after_reindexing(self):
        with self.assertRaises(ValueError):
            verify_sample([("PMC1234", "Changed", "Text")])

    def test_reject_damaged_or_invalid_vectors(self):
        row = struct.pack("<384f", 1, *([0] * 383))
        self.assertEqual(vector(row, sha256(row).digest()), row)
        with self.assertRaises(ValueError):
            vector(row, b"")
        for bad in [b"", bytes(len(row)), struct.pack("<384f", math.nan, *([0] * 383))]:
            with self.assertRaises(ValueError):
                vector(bad, sha256(bad).digest())
