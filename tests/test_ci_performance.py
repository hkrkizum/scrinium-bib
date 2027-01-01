"""Exercise the actual job guards without contacting GitHub."""

import hashlib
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
        for file in [
            "tests/performance/run.py",
            "tests/performance/baselines.json",
            "tests/test_perf_baseline.py",
            "tests/bench_word_many.py",
        ]:
            self.assertEqual(classify([file]), "desktop")
        self.assertIn("github.event.repository.visibility == 'public'", perf)
        self.assertIn("github.ref_type == 'branch'", perf)
        self.assertIn("github.repository == 'hkrkizum/scrinium-bib'", perf)

    def test_desktop_cache_key_inputs_are_shared_and_preserve_cross_jobs(self):
        setup = (ROOT / ".github/actions/setup/action.yml").read_text()
        build = (ROOT / ".github/workflows/build.yml").read_text()
        perf = (ROOT / ".github/workflows/performance.yml").read_text()
        for workflow in [build, perf]:
            self.assertNotRegex(
                workflow, r"(?m)^ +(?:CARGO|CC|CXX|CFLAGS|CMAKE|RUST)\w*:"
            )
            self.assertIn("uses: ./.github/actions/setup", workflow)
        self.assertIn("env.SCOPE == 'full' && 'desktop' || env.SCOPE", build)
        self.assertRegex(perf, r"profile: desktop\s+lane: desktop")
        self.assertLess(
            setup.index("ci_cache.py start"), setup.index("Swatinem/rust-cache@")
        )
        self.assertIn(
            "shared-key: ${{ inputs.lane }}-${{ steps.cache.outputs.key }}", setup
        )
        self.assertIn("save-if: ${{ steps.cache.outputs.save }}", setup)
        from ci_cache import environment

        self.assertEqual(
            environment("desktop"),
            {
                "CARGO_BUILD_JOBS": "2",
                "CARGO_INCREMENTAL": "0",
                "CARGO_TERM_COLOR": "always",
            },
        )
        self.assertEqual(environment("cross")["CARGO_BUILD_JOBS"], "4")
        with self.assertRaises(ValueError):
            environment("other")

    def test_cache_report_distinguishes_partial_restore_from_miss_and_failure(self):
        from ci_cache import report

        original = {
            "START": "10.5",
            "RESTORE_START": "44.5",
            "CLEAN": "true",
            "NIX_RESULT": "success",
            "NIX_LOOKUP": "true",
            "NIX_RESTORED": "key",
            "RESTORE_RESULT": "success",
            "RESTORE_EXACT": "false",
        }

        def render(deps=False, **values):
            return report({**original, **values}, 90, deps)

        self.assertIn("Nix | Hit | 34.0", render())
        self.assertIn("Cargo | Exact miss | 45.5", render())
        self.assertIn("No compiled dependencies observed", render())
        self.assertIn("Compiled dependencies restored", render(True))
        self.assertIn("Cargo | Exact hit", render(True, RESTORE_EXACT="true"))
        self.assertIn("Already present", render(True, CLEAN="false"))
        self.assertIn("Lookup hit only", render(NIX_RESTORED=""))
        self.assertIn("Nix | Miss", render(NIX_RESTORED="", NIX_LOOKUP="false"))
        self.assertIn(
            "Cargo | skipped | —", render(RESTORE_RESULT="skipped", RESTORE_START="")
        )
        self.assertIn("Nix | failure", render(NIX_RESULT="failure"))
        self.assertIn("Cargo | Unknown", render(RESTORE_EXACT=""))

    def test_desktop_environment_reproduces_the_main_build_restore_key(self):
        from ci_cache import environment

        # Pinned rust-cache v2.9.3, rustc on main 60c0f3c, runs
        # 53120925207 (Build) and 53132231452 (Performance before shared setup).
        def prefix(env):
            rust = "1.100.1 x86_64-unknown-linux-gnu 20ddd01716a87c0fcf06ae4752d85a4abc15bcdf"
            fields = "".join(f"{k}={v}" for k, v in sorted(env.items()))
            return hashlib.sha1(
                (rust + fields).encode(), usedforsecurity=False
            ).hexdigest()[:8]

        values = environment("desktop")
        self.assertEqual(prefix(values), "f9f48f0d")
        del values["CARGO_TERM_COLOR"]
        self.assertEqual(prefix(values), "1fd829d9")

    def test_new_and_old_cargo_output_layouts_are_detected(self):
        from tempfile import TemporaryDirectory

        from ci_cache import compiled

        with TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "other.rlib").touch()
            self.assertFalse(compiled(root))
            for relative in (
                "target/debug/deps/liba.rmeta",
                "crates/gui/target/debug/build/a/hash/out/liba.rlib",
            ):
                path = root / relative
                path.parent.mkdir(parents=True)
                path.touch()
                self.assertTrue(compiled(root))
                path.unlink()

    def test_summary_is_wired_to_the_pinned_outputs(self):
        setup = (ROOT / ".github/actions/setup/action.yml").read_text()
        for item in (
            "steps.nix.outputs.restored-key",
            "steps.nix.outputs.hit-primary-key",
            "steps.rust.outputs.cache-hit",
            "steps.rust.outcome",
            "steps.nix.outcome",
        ):
            self.assertIn(item, setup)
        self.assertRegex(
            setup, r"(?s)Swatinem/rust-cache@.+if: always\(\).+ci_cache.py report"
        )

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
