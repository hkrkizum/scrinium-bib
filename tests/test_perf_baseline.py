"""A performance threshold must be traceable to five comparable main runs."""

import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from performance import run
from performance.collect import candidate, evidence, verify_run


def sample(number, **metadata):
    commit = "a" * 64
    meta = {
        "id": number,
        "run_attempt": 1,
        "head_sha": commit,
        "head_branch": "main",
        "html_url": f"https://github.com/hkrkizum/scrinium-bib/actions/runs/{number}",
        "path": ".github/workflows/performance.yml",
        "event": "workflow_dispatch",
        "status": "completed",
        "conclusion": "success",
        "head_repository": {"full_name": "hkrkizum/scrinium-bib"},
        **metadata,
    }
    manifest = {
        "schema_version": 1,
        "measurement_version": 1,
        "commit": commit,
        "suite": "standard",
        "run_id": str(number),
        "attempt": "1",
        "runner": "ubuntu-24.04",
        "image": "v7",
        "cpu": "test",
        "platform": "Linux-x86_64",
        "cases": run.plan("standard"),
    }
    lines = [
        {
            "status": "pass",
            **manifest,
            **run.conditions(manifest, case),
            "timings": {"step": {"median_ms": float(number), "n": 5}},
        }
        for case in manifest["cases"]
    ]
    return meta, lines


class Baselines(unittest.TestCase):
    def test_minimum_distinct_sources_and_review_round_trip(self):
        sources = [verify_run(*sample(n)) for n in range(1, 6)]
        self.assertFalse(candidate(sources[:4]))
        with self.assertRaises(ValueError):
            candidate(sources[:4] + sources[:1])
        data = candidate(sources)
        self.assertEqual(data["Q02"]["step"]["medians_ms"], [1, 2, 3, 4, 5])
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / "candidate.json"
            path.write_text(json.dumps(data))
            with patch.object(run, "BASELINES", path):
                self.assertEqual(run.reviewed(), data)

    def test_accept_only_the_published_main_run_and_exact_attempt(self):
        for key, value in [
            ("head_branch", "feat/change"),
            ("conclusion", "failure"),
            ("event", "pull_request"),
            ("path", "demo.yml"),
            ("run_attempt", 2),
            ("head_sha", "b" * 40),
            ("id", 9),
            ("head_repository", {"full_name": "fork/scrinium-bib"}),
        ]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                meta, rows = sample(1)
                meta[key] = value
                verify_run(meta, rows)

    def test_missing_duplicate_and_truncated_cases_invalidate_the_run(self):
        meta, rows = sample(8)
        for damaged in (
            rows[:-1],
            rows + rows[:1],
            [{**rows[0], "total_metrics": 2}, *rows[1:]],
        ):
            with self.assertRaises(ValueError):
                verify_run(meta, damaged)

    def test_do_not_pool_changed_conditions_or_failed_metrics(self):
        for key, value in [
            ("cycles", 4),
            ("workers", 2),
            ("fixture", "other"),
            ("status", "fail"),
            ("timings", {"step": {"n": 1, "median_ms": float("nan")}}),
        ]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                meta, rows = sample(12)
                rows[0][key] = value
                verify_run(meta, rows)
        meta, rows = sample(6)
        rows[0]["status"] = "warn"
        base = candidate(
            [verify_run(*sample(n)) for n in range(1, 5)] + [verify_run(meta, rows)]
        )
        self.assertNotIn("L01", base)
        self.assertIn("Q01", base)

    def test_progress_separates_incomplete_and_excluded_series(self):
        from performance.collect import progress

        sample_runs = [verify_run(*sample(n)) for n in range(1, 6)]
        last = sample_runs[-1][1]
        last[0]["status"] = "warn"
        last[1]["timings"]["step"]["median_ms"] = 0
        last[2]["timings"] = {}
        report = progress(sample_runs)
        self.assertEqual(report["L01"]["step"], {"accepted": 4, "remaining": 1})
        self.assertEqual(report["L02"]["step"], report["L01"]["step"])
        self.assertEqual(report["L03"]["step"], report["L01"]["step"])
        self.assertEqual(report["Q01"]["step"], {"accepted": 5, "remaining": 0})
        with self.assertRaises(ValueError):
            progress([sample_runs[0], sample_runs[0]])

    def test_do_not_combine_hardware_or_compare_a_different_cpu(self):
        from performance.metrics import comparison

        same = [verify_run(*sample(n)) for n in range(1, 6)]
        base = candidate(same)["Q01"]["step"]
        meta, rows = sample(6)
        for row in rows:
            row["cpu"] = "another cpu"
        other = verify_run(meta, rows)
        with self.assertRaises(ValueError):
            candidate([*same[:4], other])
        key = run.conditions(rows[6], "Q01")
        self.assertEqual(
            comparison({"median_ms": 999}, key, base)["status"], "not_comparable"
        )
        rows[0]["cpu"] = None
        with self.assertRaises(ValueError):
            verify_run(meta, rows)

    def test_progress_report_separates_distinct_cpus(self):
        from performance.collect import reports

        first = verify_run(*sample(1))
        meta, rows = sample(2)
        for row in rows:
            row["cpu"] = "another cpu"
        data = reports([first, verify_run(meta, rows)])
        self.assertEqual(set(data), {"test", "another cpu"})
        self.assertEqual(data["test"]["Q01"]["step"]["remaining"], 4)

    def test_parse_only_result_lines(self):
        _, rows = sample(7)
        log = "step echo PERF_RESULT ignored\n" + "\n".join(
            "Performance\tReport\t2027-01-01T00:00:00.000Z PERF_RESULT "
            + json.dumps(row)
            for row in rows
        )
        self.assertEqual(evidence(log), rows)


if __name__ == "__main__":
    unittest.main()
