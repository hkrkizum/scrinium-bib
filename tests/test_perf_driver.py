"""Reject partial, stale and invalid local measurements."""

import contextlib
import io
import json
import os
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from time import monotonic
from unittest.mock import patch

from performance import run, scenarios
from performance.observation import phase
from performance.scenarios import Failure, execute, require_time, series, soak, styles


class Driver(unittest.TestCase):
    def test_late_stderr_does_not_replace_measurements_or_hide_failures(self):
        def child(code):
            return execute([sys.executable, "-c", code], monotonic() + 10)

        text = child(
            "import sys\nprint(42, flush=True)\nprint('shutdown', file=sys.stderr)"
        )
        self.assertEqual(text.strip(), "42")
        with self.assertRaises(Failure):
            child("raise AssertionError('private trace')")

    def test_headless_cases_warm_and_measure_the_same_runtime_tests(self):
        manifest = "crates/reference-runtime/Cargo.toml"
        for case in ("Q03", "Q04", "S02", "S03"):
            with (
                self.subTest(case=case),
                patch.object(scenarios.subprocess, "run") as build,
            ):
                scenarios.prepare([case])
                warmed = [call.args[0] for call in build.call_args_list]
                self.assertTrue(
                    any(
                        manifest in cmd and "--no-run" in cmd and "--lib" in cmd
                        for cmd in warmed
                    )
                )
            with (
                self.subTest(case=case),
                patch.object(
                    scenarios, "execute", return_value=f"PERF_{case} {{}}"
                ) as execute_case,
                patch.object(scenarios, "target", return_value=Path(".")),
                patch.object(scenarios, "workloads"),
            ):
                scenarios.measure(case, 1, 1, monotonic() + 10)
                tests = [
                    call.args[0]
                    for call in execute_case.call_args_list
                    if "-E" in call.args[0]
                ]
                self.assertEqual(len(tests), 5 if case == "S03" else 1)
                for command in tests:
                    self.assertIn(manifest, command)
                    self.assertIn("--lib", command)
                    self.assertIn("--no-tests", command)
                    self.assertIn("fail", command)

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
        self.assertNotIn("M02-editor", run.plan("standard"))
        self.assertNotIn("M02-import", run.plan("standard"))
        with self.assertRaises(ValueError):
            Screen.edit(Mock(), "other")

    def test_preparation_reports_build_costs_separately_even_on_failure(self):
        import subprocess

        with TemporaryDirectory() as folder:
            summary = Path(folder) / "summary"
            with (
                contextlib.redirect_stdout(io.StringIO()),
                patch.object(
                    scenarios, "monotonic", side_effect=[0, 12, 12, 14, 14, 15]
                ),
                patch.object(
                    scenarios.subprocess,
                    "run",
                    side_effect=[
                        None,
                        None,
                        subprocess.CalledProcessError(1, ["cargo"]),
                    ],
                ),
                self.assertRaises(subprocess.CalledProcessError),
            ):
                scenarios.prepare(["Q01", "Q02", "Q03"], summary=summary)
            report = summary.read_text()
            self.assertIn("Desktop (debug) | 12.0 | OK", report)
            self.assertIn("Reference CLI (release) | 2.0 | OK", report)
            self.assertIn("Citation example (debug) | 1.0 | Failed", report)
            self.assertNotIn("Runtime tests", report)
            self.assertNotIn("PERF_RESULT", report)

    def test_serial_plan(self):
        self.assertEqual(run.plan("quick"), ["L01", "L02", "L03"])
        self.assertEqual(run.plan("weekly"), ["S01", "S02", "S03", "A01", "T01"])
        self.assertEqual(
            run.plan("diagnose", "M01"), ["control", "M01-docx", "M01-odt", "A01"]
        )
        self.assertEqual(
            run.plan("standard"), run.plan("memory") + ["Q01", "Q02", "Q03", "Q04"]
        )
        with self.assertRaises(ValueError):
            run.plan("diagnose", "perf:custom")
        with self.assertRaises(TimeoutError):
            require_time(130, now=11, required=120)

    def test_cold_samples_excluded_and_incomplete_series_rejected(self):
        prefix = "works=1000 seed=17 samples=30 page=50 profile=standard\nseed_ms=1.2\nbuild_index_ms=2\n"

        def output(n):
            return prefix + "\n".join(
                "PERF_SERIES "
                + json.dumps(
                    {"metric": key, "rows": 1, "first_ms": 151, "samples_ms": [5] * n}
                )
                for key in (
                    "page_first",
                    "edit_and_search",
                    "detail",
                    "order_year_asc",
                    *(f"probe_{i}" for i in range(90)),
                )
            )

        data = series(output(30), 1000, "standard")
        self.assertEqual(data["first_ms"]["detail"], 151)
        self.assertEqual(data["samples_ms"]["detail"], [5] * 30)
        for text in [
            output(29),
            output(30).rsplit("\n", 1)[0],
            prefix,
            output(30).replace("1000", "10000"),
        ]:
            with self.assertRaises(ValueError):
                series(text, 1000, "standard")
        with self.assertRaises(ValueError):
            styles("NLM 1 first 1 1 2 0 0 0 0")

    def test_reviewed_baselines_require_distinct_runs(self):
        runs = [
            {
                "commit": "a" * 40,
                "url": f"https://github.com/hkrkizum/scrinium-bib/actions/runs/{i}",
            }
            for i in range(1, 6)
        ]
        base = {
            "conditions": {"case": "Q02", "runner": "ubuntu-24.04", "cpu": "test"},
            "medians_ms": [30] * 5,
            "sources": runs,
        }
        with (
            TemporaryDirectory() as folder,
            patch.object(run, "BASELINES", Path(folder) / "base.json"),
        ):
            run.write(run.BASELINES, {"Q02": {"scroll": base}})
            self.assertEqual(run.reviewed()["Q02"]["scroll"], base)
            for cpu in (None, "   ", 1):
                bad_key = base["conditions"] | {"cpu": cpu}
                run.write(
                    run.BASELINES, {"Q02": {"scroll": base | {"conditions": bad_key}}}
                )
                with self.assertRaises(ValueError):
                    run.reviewed()
            for bad in [
                runs[:-1],
                runs[:1] * 5,
                [{"url": "elsewhere", "commit": "main"}] * 5,
            ]:
                run.write(run.BASELINES, {"Q02": {"scroll": base | {"sources": bad}}})
                with self.assertRaises(ValueError):
                    run.reviewed()

    def test_partial_transfer_cannot_serve_as_stress_result(self):
        with self.assertRaises(ValueError):
            run.checks("S01", {"checks": 5}, None)

    def test_incomplete_heap_cannot_pass(self):
        heap = {
            "before_bytes": 0,
            "after_bytes": 10,
            "before_blocks": 0,
            "after_blocks": 1,
            "allocations": 5,
            "overflow": 0,
            "peak_bytes": 100,
            "allocated_bytes": 180,
            "top": [{"offset": 113}],
        }
        self.assertEqual(
            run.checks("A01", {"allocation": heap}, None)["status"], "pass"
        )
        for extra in [
            {"overflow": 1},
            {"top": []},
            {"peak_bytes": 0},
            {"after_bytes": 101},
        ]:
            with self.assertRaises(ValueError):
                run.checks("A01", {"allocation": heap | extra}, None)

    def test_soak_rejects_gaps_shortening_and_restart(self):
        trace = [
            {
                "elapsed_seconds": i * 10,
                "operations": min(18, max(0, (i - 65) // 30)),
                "phase": phase(i * 10),
                "pid": 123,
                "birth": 44,
                "anon_bytes": 432,
                "fd": 4,
                "threads": 2,
                "rss_bytes": 621,
                "descendants": 0,
                "cpu_seconds": i,
            }
            for i in range(721)
        ]
        self.assertTrue(
            soak(
                {
                    "soak_samples": trace,
                    "duration_seconds": 7200,
                    "cycles_completed": 18,
                }
            )
        )
        for changed in [
            trace[:-3],
            trace[:51] + trace[55:],
            trace[:361] + trace[:360],
            [*trace[:-1], trace[-1] | {"birth": 99}],
            [*trace[:-1], trace[-1] | {"operations": 19}],
            [r | {"operations": 0} for r in trace],
        ]:
            with self.assertRaises(ValueError):
                soak(
                    {
                        "soak_samples": changed,
                        "duration_seconds": 7200,
                        "cycles_completed": 18,
                    }
                )

    def test_missing_manifest_fails_and_reaches_job_summary(self):
        with TemporaryDirectory() as folder:
            path = Path(folder) / "step.md"
            with (
                patch.dict(
                    os.environ,
                    {"GITHUB_STEP_SUMMARY": str(path), "SCRINIUM_PERF_OUT": folder},
                ),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                self.assertEqual(run.entry(["report"]), 1)
            self.assertIn("missing_or_invalid_run", path.read_text())

    def test_partial_run_is_not_previous_success_and_report_is_bounded(self):
        with (
            TemporaryDirectory() as folder,
            patch.dict(os.environ, {"SCRINIUM_PERF_OUT": folder}),
        ):
            os.environ["GITHUB_STEP_SUMMARY"] = str(Path(folder) / "summary.md")
            manifest = run.begin("quick", "L03")
            data = {
                "cycles_completed": 4,
                "first": {"anon_bytes": 1048576},
                "steady": {"anon_bytes": 2097152},
                "after_idle": {
                    "anon_bytes": 3145728,
                    "peak_sampled_anon_bytes": 5242880,
                },
                "app_after_each_close_mib": [1] * 4,
                "children_after_each_close": [0] * 4,
                "resources": {
                    "owned_workers_after_deadline": 0,
                    "remaining_subscriptions": 0,
                },
                "samples_ms": {"ui": [3] * 100000},
            }
            for case in manifest["cases"]:
                run.save(manifest, case, data, 1)
            with contextlib.redirect_stdout(io.StringIO()) as buf:
                self.assertEqual(run.report(), 0)
            self.assertLess(len(buf.getvalue()), 256 * 1024)
            self.assertEqual(buf.getvalue().count("PERF_RESULT "), 3)
            summary = Path(os.environ["GITHUB_STEP_SUMMARY"]).read_text()
            self.assertIn("1.0 / 2.0 / 5.0 / 3.0", summary)
            missing = data.copy()
            del missing["after_idle"]
            with self.assertRaises(ValueError):
                run.checks("L01", missing, 4)
            bad = run.begin("quick", "L03")
            run.save(bad, "L02", dict(data, correct=False), 1)
            (Path(folder) / bad["run"] / "L01.json").write_text("{")
            with contextlib.redirect_stdout(io.StringIO()) as buf:
                self.assertNotEqual(run.report(), 0)
            self.assertIn("unexpected_result", buf.getvalue())
            self.assertIn("missing_measurement", buf.getvalue())
            self.assertIn("invalid_measurement", buf.getvalue())


if __name__ == "__main__":
    unittest.main()
