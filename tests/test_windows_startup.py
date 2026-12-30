"""Validate packaged GUI measurements independently of the Windows runner."""

import unittest
from pathlib import Path

from windows_startup import report, selected


class Startup(unittest.TestCase):
    def test_window_must_be_ours_visible_and_open_on_the_fixture(self):
        args = (123, "Scrinium Bib - C:/Temp/test.sqlite3", True)
        self.assertTrue(selected(*args, 123, "test.sqlite3"))
        self.assertFalse(selected(*args, 321, "test.sqlite3"))
        self.assertFalse(selected(*args, 123, "other.sqlite3"))
        self.assertFalse(selected(*args[:2], False, 123, "test.sqlite3"))

    def test_report_separates_resident_from_committed_memory(self):
        stats = report([(120, 151), (80, 160), (100, 140)])
        self.assertEqual(stats["median_working_set_mib"], 100)
        self.assertEqual(stats["peak_sampled_commit_mib"], 160)
        with self.assertRaises(ValueError):
            report([])

    def test_exercise_runs_on_the_unpacked_binary(self):
        workflow = Path(__file__).resolve().parents[1] / ".github/workflows/build.yml"
        steps = (
            workflow.read_text()
            .split("\n  windows:\n")[1]
            .split("\n  release-test:")[0]
        )
        self.assertIn("python tests/windows_startup.py package/scrinium-bib.exe", steps)


if __name__ == "__main__":
    unittest.main()
