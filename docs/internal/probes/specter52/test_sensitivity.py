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

    def test_extended_comparisons_cover_quantization_size_and_fusion(self):
        import sensitivity

        pairs = sensitivity.pairs(extended=True)
        self.assertIn(("e5-base-fp32", "e5-base-int8"), pairs)
        self.assertIn(("rrf-e5-fp32", "e5-fp32"), pairs)
        self.assertIn(("rrf-e5-base-fp32", "rrf-e5-fp32"), pairs)
        self.assertEqual(len(set(pairs)), 10)
