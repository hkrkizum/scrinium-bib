"""Contracts shared by local and hosted measurements."""

import unittest

from performance.metrics import comparison, distribution, evaluate, retention


class Performance(unittest.TestCase):
    def test_memory_threshold_and_missing_data(self):
        def sample(data):
            return retention(data, [0] * len(data))["pattern"]

        self.assertEqual(sample([0] * 15), "insufficient")
        self.assertEqual(sample([0] * 8 + [1] * 4 + [2] * 4), "stable")
        self.assertEqual(sample([0] * 8 + [1] * 4 + [2.1] * 4), "growing")
        self.assertEqual(sample([0] * 8 + [3] * 4 + [1] * 4), "variable")
        self.assertEqual(sample([None] + [1] * 15), "insufficient")
        self.assertEqual(sample([10, 80, 160, 240] + [240] * 12), "stable")
        self.assertTrue(retention([1] * 16, [0] * 15 + [1])["children_after_close"])

    def test_nearest_rank_and_no_invalid_samples(self):
        self.assertEqual(distribution(list(range(30, 0, -1)))["p95_ms"], 29)
        self.assertTrue(distribution([7] * 29)["p95_reference_only"])
        self.assertFalse(distribution([7] * 30)["p95_reference_only"])
        for values in [[], [None], [float("nan")], [-1], [True]]:
            with self.assertRaises(ValueError):
                distribution(values)

    def test_no_speed_gate_for_incompatible_or_unreviewed_data(self):
        observed = distribution([30] * 30)
        condition = {"profile": "debug"}
        base = {"conditions": condition, "medians_ms": [20] * 5}
        for candidate in [
            None,
            {},
            dict(base, conditions={}),
            dict(base, medians_ms=[0] * 5),
            dict(base, medians_ms=[10] * 4),
        ]:
            self.assertEqual(
                comparison(observed, condition, candidate)["status"], "not_comparable"
            )
        for ms, warning in [(25, False), (25.01, True), (24, False)]:
            row = comparison(distribution([ms] * 30), condition, base)
            self.assertEqual(row["status"], "warn" if warning else "ok")
        self.assertEqual(
            comparison(
                distribution([120] * 30), condition, dict(base, medians_ms=[100] * 5)
            )["status"],
            "ok",
        )

    def test_unreleased_resource_and_invalid_operation_override_warning(self):
        data = {
            "cycles_completed": 16,
            "app_after_each_close_mib": list(range(16)),
            "children_after_each_close": [0] * 16,
            "resources": {
                "remaining_subscriptions": 0,
                "owned_workers_after_deadline": 0,
            },
        }
        self.assertEqual(evaluate(data, 16)["status"], "warn")
        for key in ["remaining_subscriptions", "owned_workers_after_deadline"]:
            broken = dict(data, resources={**data["resources"], key: 1})
            self.assertEqual(evaluate(broken, 16)["status"], "fail")
        for broken in [
            dict(data, cycles_completed=0),
            dict(data, resources={}),
            dict(data, app_after_each_close_mib=[1] * 15 + [None]),
        ]:
            self.assertEqual(evaluate(broken, 16)["status"], "error")
        self.assertEqual(evaluate(dict(data, correct=False), 16)["status"], "fail")


if __name__ == "__main__":
    unittest.main()
