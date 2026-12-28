"""Launch the real worker supervisor on CI, using no Office APIs or dependencies."""

import io
import json
import os
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch
from xml.etree import ElementTree as ET

import run_word_e2e as runner


def worker(record, mode):
    record({"stage": "B1.cite1"})
    if mode == "hang":
        time.sleep(30)
    if mode == "crash":
        raise OSError("do not expose private paths")
    if mode == "fail":
        raise RuntimeError("No picker")
    return {"pid": os.getpid()}


class Supervisor(unittest.TestCase):
    def setUp(self):
        self.enterContext(patch("sys.stdout", io.StringIO()))
        self.enterContext(patch("sys.stderr", io.StringIO()))

    def test_child_returns_observations_from_another_process(self):
        events = []
        reply = runner.isolate(worker, ("ok",), events.append, 10)
        self.assertNotEqual(reply["pid"], os.getpid())
        self.assertEqual(events, [{"stage": "B1.cite1"}])

    def test_failures_and_timeouts_are_hard_errors_without_replays(self):
        for mode, reason in (
            ("fail", "No picker"),
            ("crash", "OSError"),
            ("hang", "timed out"),
        ):
            with self.subTest(mode=mode):
                events = []
                with self.assertRaisesRegex(RuntimeError, reason) as failure:
                    runner.isolate(
                        worker, (mode,), events.append, 1 if mode == "hang" else 10
                    )
                self.assertNotIn("private", str(failure.exception))
                self.assertLessEqual(len(events), 1)

    def test_explicit_request_requires_local_windows_and_a_trial_directory(self):
        for platform, environment in [
            ("linux", {}),
            (
                "win32",
                {
                    "GITHUB_ACTIONS": "true",
                    "SCRINIUM_WORD_TRIAL": "trial",
                    "LOCALAPPDATA": "root",
                },
            ),
            (
                "win32",
                {"CI": "1", "SCRINIUM_WORD_TRIAL": "trial", "LOCALAPPDATA": "root"},
            ),
            ("win32", {}),
        ]:
            with (
                patch.object(runner.sys, "platform", platform),
                patch.dict(os.environ, environment, clear=True),
                patch.object(runner, "isolate") as start,
            ):
                self.assertNotEqual(runner.main(["--word-e2e"]), 0)
                start.assert_not_called()

    def test_no_implicit_launch(self):
        with patch.object(runner, "isolate") as start, self.assertRaises(SystemExit):
            runner.main([])
        start.assert_not_called()

    def test_reports_exact_stage_for_timeout_failure_or_success(self):
        with tempfile.TemporaryDirectory() as root:
            for fail in (True, False):
                folder = Path(root) / str(fail)
                folder.mkdir()

                def fake_isolate(_fn, args, record, _seconds, fail=fail, folder=folder):
                    self.assertEqual(args[1], folder / "trial.docx")
                    record({"stage": "B2.update1"})
                    if fail:
                        raise RuntimeError("timed out")
                    record({"stage": "B3.reopened", "result": {"status": "PASS"}})

                with patch.object(runner, "isolate", fake_isolate):
                    self.assertEqual(runner.report(Path(root), folder), int(fail))
                report = json.loads((folder / "report.json").read_text(encoding="utf8"))
                self.assertEqual(report["status"], "FAIL" if fail else "PASS")
                self.assertEqual(
                    report["stage"], "B2.update1" if fail else "B3.reopened"
                )
                suite = ET.parse(folder / "junit.xml")
                self.assertEqual(len(suite.findall(".//failure")), int(fail))

    def test_missing_end_of_journey_cannot_result_in_pass(self):
        with tempfile.TemporaryDirectory() as root, patch.object(runner, "isolate"):
            self.assertNotEqual(runner.report(Path(root), Path(root)), 0)


if __name__ == "__main__":
    unittest.main()
