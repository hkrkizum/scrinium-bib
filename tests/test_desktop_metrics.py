"""Regression tests for the desktop lifetime and continuous session sampler."""

import unittest

from performance.observation import Lifetime, phase


class Observations(unittest.TestCase):
    def test_last_release_and_reattaching_are_different(self):
        value = Lifetime()
        value.add("+subscription")
        self.assertEqual(value.live, 1)
        value.add("-subscription")
        self.assertEqual(value.live, 0)
        with self.assertRaises(AssertionError):
            value.add("-subscription")

    def test_never_operate_during_idle(self):
        self.assertEqual(
            [phase(i) for i in [0, 899, 900, 6299, 6300, 7200]],
            ["initial", "initial", "exercise", "exercise", "final", "final"],
        )

    def test_counts_are_not_inferred_from_elapsed_time(self):
        value = Lifetime()
        for event in (
            "request",
            "exports",
            "request",
            "+subscription",
            "+subscription",
            "-subscription",
        ):
            value.add(event)
        self.assertEqual((value.requests, value.exports, value.live), (2, 1, 1))


if __name__ == "__main__":
    unittest.main()
