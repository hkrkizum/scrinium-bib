"""Exercise the actual job guards without contacting GitHub."""

import re
import unittest
from pathlib import Path
from types import SimpleNamespace as Context

from ci_performance import plan
from ci_scope import classify

ROOT = Path(__file__).resolve().parents[1]
REPO = "hkrkizum/scrinium-bib"


def github(
    event="pull_request", ref="refs/pull/1/merge", visibility="public", repo=REPO
):
    return Context(
        repository=repo,
        event_name=event,
        ref=ref,
        ref_type="tag" if ref.startswith("refs/tags/") else "branch",
        event=Context(repository=Context(visibility=visibility)),
    )


class PerformanceCI(unittest.TestCase):
    def test_schedule_and_manual_input_allowlist(self):
        self.assertEqual(plan("schedule", "17 18 * * 1,4", "", ""), ("standard", "L03"))
        self.assertEqual(plan("schedule", "17 18 * * 6", "", ""), ("weekly", "L03"))
        for suite in ["weekly", "quick", "standard", "diagnose"]:
            self.assertEqual(
                plan("workflow_dispatch", "", suite, "M02"), (suite, "M02")
            )
        for args in [
            ("schedule", "bad", "", ""),
            ("workflow_dispatch", "", "x", "L03"),
            ("workflow_dispatch", "", "quick", "L05"),
            ("push", "", "quick", "L03"),
        ]:
            with self.assertRaises(ValueError):
                plan(*args)

    def test_workflow_wiring(self):
        build = (ROOT / ".github/workflows/build.yml").read_text()
        perf = (ROOT / ".github/workflows/performance.yml").read_text()
        setup = (ROOT / ".github/actions/setup/action.yml").read_text()
        self.assertEqual(build.count("mise run perf:quick"), 1)
        self.assertLess(
            build.index('exit "$status"'), build.index("mise run perf:quick")
        )
        self.assertIn("if: needs.changes.outputs.source == ''", build)
        self.assertIn("inputs.save-cache", setup)
        self.assertIn("save-cache: 'false'", perf)
        self.assertEqual(re.findall("runs-on: (.*)", perf), ["ubuntu-24.04"])
        self.assertIn("persist-credentials: false", perf)
        self.assertIn("contents: read", perf)
        self.assertIn("cancel-in-progress: false", perf)
        self.assertEqual(perf.count("cron:"), 2)
        self.assertNotRegex(
            perf,
            r"pull_request_target|upload-artifact|secrets\.|self-hosted|: write|actions/cache",
        )
        for file in ["tests/performance/run.py", "tests/performance/baselines.json"]:
            self.assertEqual(classify([file]), "desktop")
        self.assertIn("github.event.repository.visibility == 'public'", perf)
        self.assertIn("github.ref_type == 'branch'", perf)
        self.assertIn("github.repository == 'hkrkizum/scrinium-bib'", perf)

    def test_short_route(self):
        build = (ROOT / ".github/workflows/build.yml").read_text()
        step = build.split("name: Verify desktop lifecycle", 1)[1].split("env:", 1)[0]
        # An exact expression check ties the event matrix to the workflow.
        expr = " ".join(step.split("if: >-", 1)[1].split())
        self.assertEqual(
            expr,
            "github.repository == 'hkrkizum/scrinium-bib' && github.event.repository.visibility == 'public' && (env.SCOPE == 'desktop' || env.SCOPE == 'full') && (github.event_name == 'pull_request' || (github.event_name == 'push' && github.ref == 'refs/heads/main') || (github.event_name == 'workflow_dispatch' && github.ref_type == 'branch' && inputs.compare_e2e && inputs.release_test == 'none'))",
        )

        def eligible(g, scope, compare=False, release="none"):
            return (
                g.repository == REPO
                and g.event.repository.visibility == "public"
                and scope in ("desktop", "full")
                and (
                    g.event_name == "pull_request"
                    or (g.event_name == "push" and g.ref == "refs/heads/main")
                    or (
                        g.event_name == "workflow_dispatch"
                        and g.ref_type == "branch"
                        and compare
                        and release == "none"
                    )
                )
            )

        for scope in ("docs", "core", "compare", "desktop", "full"):
            self.assertEqual(eligible(github(), scope), scope in ("desktop", "full"))
        for g in [
            github("push", "refs/tags/v1"),
            github(visibility=None),
            github(visibility="private"),
            github(repo="other/project"),
        ]:
            self.assertFalse(eligible(g, "full"))
        dispatch = github("workflow_dispatch", "refs/heads/dev")
        self.assertTrue(eligible(github("push", "refs/heads/main"), "full"))
        self.assertTrue(eligible(dispatch, "desktop", True))
        for mode in ("reuse", "fallback"):
            self.assertFalse(eligible(dispatch, "full", True, mode))


if __name__ == "__main__":
    unittest.main()
