"""Regression tests for the desktop lifetime and continuous session sampler."""

import os
import subprocess
import sys
import unittest
from types import SimpleNamespace
from unittest.mock import patch

from performance.metrics import retention
from performance.observation import Lifetime, Session, phase


class Observations(unittest.TestCase):
    def test_edit_diagnostics_do_not_change_the_standard_sequence(self):
        from unittest.mock import Mock, call

        from performance.desktop import Screen

        for case, expected in [
            ("M02", [call.edit_authors(), call.import_preview()]),
            ("M02-editor", [call.edit_authors()]),
            ("M02-import", [call.import_preview()]),
        ]:
            screen = Mock()
            Screen.edit(screen, case)
            self.assertEqual(screen.method_calls, expected)
        with self.assertRaises(ValueError):
            Screen.edit(Mock(), "other")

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

    @unittest.skipUnless(sys.platform == "linux", "requires Linux procfs")
    def test_unreaped_child_is_not_reported_as_released(self):
        observer = Session(SimpleNamespace(pid=os.getpid(), poll=lambda: None))
        with subprocess.Popen(
            [sys.executable, "-I", "-S", "-c", "import sys; sys.stdin.read()"],
            stdin=subprocess.PIPE,
        ) as child:
            try:
                child.stdin.close()
                os.waitid(os.P_PID, child.pid, os.WEXITED | os.WNOWAIT)
                sample = observer.sample()
                self.assertEqual(sample["descendants"], 1)
                self.assertEqual(sample["unreaped_children"], 1)
                self.assertIsNone(sample["direct_child_anon_bytes"])
            finally:
                child.wait(timeout=5)
        self.assertEqual(observer.sample()["descendants"], 0)

    def test_direct_memory_peaks_and_recycled_pid(self):
        app = SimpleNamespace(pid=1, poll=lambda: None)
        tree = {1: {2}, 2: {3}, 3: set()}
        rows = {
            n: {
                "pid": n,
                "birth": 1,
                "state": "S",
                "rss_bytes": n * 100,
                "anon_bytes": n * 50,
            }
            for n in tree
        }
        with (
            patch("performance.observation.parent_map", return_value=tree),
            patch("performance.observation.counters", side_effect=rows.get),
        ):
            observer = Session(app)
            first = observer.sample()
            self.assertEqual(first["direct_child_rss_bytes"], 200)
            self.assertEqual(first["direct_child_anon_bytes"], 100)
            self.assertEqual(first["child_tree_rss_bytes"], 500)
            tree[1].clear()
            rows[2]["birth"] = 2
            rows[1].update(rss_bytes=90, anon_bytes=70)
            second = observer.sample()
            self.assertEqual(second["descendants"], 1)
            self.assertEqual(second["direct_child_rss_bytes"], 0)
            self.assertEqual(second["child_tree_anon_bytes"], 150)
            self.assertEqual(second["peak_sampled_rss_bytes"], 100)
            self.assertEqual(second["peak_sampled_anon_bytes"], 70)
            rows[1]["birth"] = 2
            with self.assertRaises(AssertionError):
                observer.sample()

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
