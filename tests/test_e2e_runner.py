"""Check the desktop test launcher without needing a display."""

import os
import subprocess
import sys
import threading
import unittest
from contextlib import redirect_stderr, redirect_stdout
from io import StringIO
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import Mock, patch

import test_library_e2e as runner


class RunnerTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.samples = Path(tmp.name)
        self.binary = self.samples / "scrinium-bib"
        self.binary.touch()
        runtime = {
            "PATH": "/bin",
            "LD_LIBRARY_PATH": "/lib",
            "FONTCONFIG_FILE": "fonts",
            "SCRINIUM_TEST_VULKAN": "test",
            "DISPLAY": ":42",
            "SCRINIUM_CONFIG_DIR": "/personal",
            "GH_TOKEN": "private",
        }
        env = patch.dict(os.environ, runtime, clear=True)
        env.start()
        self.addCleanup(env.stop)

    def test_invalid_job_count_in_environment_is_rejected_before_launch(self):
        for value in ("0", "3"):
            with (
                self.subTest(jobs=value),
                patch.dict(os.environ, SCRINIUM_E2E_JOBS=value),
                patch.object(sys, "argv", ["e2e", str(self.binary)]),
                patch.object(runner, "run_suites") as launch,
                redirect_stderr(StringIO()) as errors,
            ):
                with self.assertRaises(SystemExit) as error:
                    runner.main()
                self.assertEqual(error.exception.code, 2)
                self.assertIn("--jobs", errors.getvalue())
                launch.assert_not_called()

    def test_parallel_suites_overlap_in_isolated_displays_and_fail_together(self):
        barrier = threading.Barrier(2, timeout=5)
        environments = {}

        def xvfb(command, *, env, stdout, **kwargs):
            self.assertIn("--auto-display", command)
            self.assertNotIn("DISPLAY", env)
            self.assertNotIn("GH_TOKEN", env)
            self.assertNotEqual(env["SCRINIUM_CONFIG_DIR"], "/personal")
            suite = env["SCRINIUM_E2E_SUITE"]
            environments[suite] = env
            barrier.wait()
            print(suite, file=stdout)
            if suite == "library":
                (Path(env["HOME"]) / "failure.png").write_bytes(b"image")
                return subprocess.CompletedProcess(command, 1)
            return subprocess.CompletedProcess(command, 0)

        with (
            patch.object(subprocess, "run", side_effect=xvfb),
            redirect_stdout(StringIO()) as log,
        ):
            result = runner.run_suites(self.binary, 2, self.samples)
        self.assertNotEqual(result, 0)
        self.assertIn("E2E jobs=2 failed=1", log.getvalue())
        self.assertEqual(set(environments), {"library", "manuscripts"})
        for key in ("HOME", "SCRINIUM_CONFIG_DIR", "XDG_RUNTIME_DIR"):
            self.assertNotEqual(
                environments["library"][key], environments["manuscripts"][key]
            )
        for name, env in environments.items():
            self.assertFalse(Path(env["HOME"]).exists())
            self.assertIn(name, (self.samples / f"{name}.log").read_text())
        self.assertEqual((self.samples / "library.png").read_bytes(), b"image")
        self.assertFalse((self.samples / "manuscripts.png").exists())

    def test_serial_runs_both_suites_once_without_a_desktop_session(self):
        calls = []

        def xvfb(command, *, env, **kwargs):
            self.assertIn("-r", command[command.index("-s") + 1].split())
            calls.append(env["SCRINIUM_E2E_SUITE"])
            return subprocess.CompletedProcess(command, 0)

        with (
            patch.object(subprocess, "run", side_effect=xvfb),
            redirect_stdout(StringIO()) as log,
        ):
            self.assertEqual(runner.run_suites(self.binary, 1, self.samples), 0)
        self.assertEqual(calls, ["library", "manuscripts"])
        self.assertIn("E2E jobs=1 failed=0", log.getvalue())

    def test_screenshot_failure_keeps_the_original_error(self):
        with (
            patch.dict(os.environ, SCRINIUM_E2E_SUITE="library"),
            patch.object(runner, "output", side_effect=OSError("no screen")) as capture,
            redirect_stderr(StringIO()) as errors,
            self.assertRaisesRegex(AssertionError, "missing control"),
            runner.capture_failure(),
        ):
            raise AssertionError("missing control")
        capture.assert_called_once()
        self.assertIn("Screenshot unavailable", errors.getvalue())

    def test_project_dialog_waits_for_the_target_after_the_overlay_changes(self):
        from test_project_scan_e2e import open_panel

        desktop = Mock()
        # The outgoing sheet has dark text in the same position. A delayed
        # overlay between sampling the button and clicking must cancel the click.
        desktop.toolbar_background.side_effect = [
            b"fading",
            b"normal",
            b"fading",
            b"normal",
            b"normal",
            b"open",
            b"open",
        ]
        desktop.pixels.return_value = bytes([20])
        desktop.wait.side_effect = lambda _, ready: self.assertEqual(
            [ready() for _ in range(5)], [False] * 4 + [True]
        )
        open_panel(desktop, b"normal", 211, (440, 353, 80, 15), "repair candidates")
        desktop.click.assert_called_once_with(1390, 211)

    def test_wait_discards_transient_frames(self):
        from test_writing_e2e import wait_for_control

        desktop = Mock()
        # A partially painted control may disappear before the final frame.
        frames = Mock(side_effect=[None, None, b"partial", None, b"ready", b"ready"])
        desktop.wait.side_effect = lambda _, ready: self.assertEqual(
            [ready() for _ in range(6)], [False] * 5 + [True]
        )
        wait_for_control(desktop, "preview", frames)


if __name__ == "__main__":
    unittest.main()
