"""Sensitivity to any one provisional topic, not an independence test."""

import unittest

from sensitivity import contrast


class Sensitivity(unittest.TestCase):
    def test_omit_shared_seed_from_either_topic_without_duplicating_it(self):
        cases = [
            ({"a", "b"}, {"x": 1.0, "y": 0.0}),
            ({"b"}, {"x": 0.5, "y": 0.5}),
            ({"c"}, {"x": 0.0, "y": 0.5}),
        ]
        result = contrast(cases, "x", "y")
        self.assertEqual(result["wins_ties_losses"], [1, 1, 1])
        self.assertAlmostEqual(result["mean_difference"], 1 / 6, places=5)
        self.assertEqual(result["without_topic"], {"a": -0.25, "b": -0.5, "c": 0.5})

    def test_refuse_empty_remainder(self):
        with self.assertRaises(ValueError):
            contrast([({"a"}, {"x": 0, "y": 0})], "x", "y")
