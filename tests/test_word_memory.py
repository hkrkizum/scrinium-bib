"""Separate growing resident memory from startup costs and orphaned workers."""

import unittest

from bench_word_screen import memory_row, retention


class RetentionTests(unittest.TestCase):
    def test_tree_and_direct_children_are_distinct(self):
        row = memory_row(
            {
                "anon_bytes": 9 * 1048576,
                "direct_child_anon_bytes": 2 * 1048576,
                "child_tree_anon_bytes": 3 * 1048576,
            }
        )
        self.assertEqual(
            (row["app_mib"], row["total_mib"], row["tree_mib"]), (9, 11, 12)
        )
        self.assertIsNone(
            memory_row(
                {
                    "anon_bytes": 1024,
                    "direct_child_anon_bytes": None,
                    "child_tree_anon_bytes": None,
                }
            )["total_mib"]
        )

    def test_a_large_warmup_does_not_imply_sustained_growth(self):
        report = retention([100, 125, 160, 190] + [240, 241, 240, 242] * 3, [0] * 16)
        self.assertEqual(report["pattern"], "stable")
        self.assertEqual(report["tail_drift_mib"], 0)
        self.assertFalse(report["children_after_close"])

    def test_a_small_but_continuous_increase_needs_investigation(self):
        report = retention(list(range(50, 82)), [0] * 32)
        self.assertEqual(report["pattern"], "growing")
        self.assertGreater(report["tail_drift_mib"], 0)

    def test_do_not_decide_from_short_missing_or_fluctuating_series(self):
        for series in [[100] * 10, [100] * 19 + [None]]:
            self.assertEqual(
                retention(series, [0] * len(series))["pattern"], "insufficient"
            )
        sample = [100] * 8 + [140] * 4 + [100] * 4
        self.assertEqual(retention(sample, [0] * 16)["pattern"], "variable")

    def test_a_lingering_worker_is_visible_despite_a_flat_total(self):
        report = retention([90] * 20, [0] * 19 + [1])
        self.assertTrue(report["children_after_close"])


if __name__ == "__main__":
    unittest.main()
