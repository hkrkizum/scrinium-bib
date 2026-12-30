"""Guard tag promotion against partial, unrelated or altered builds."""

import unittest
from unittest.mock import patch

from ci_release import artifact_ids, complete, eligible, select, validate_tag


class Release(unittest.TestCase):
    def setUp(self):
        self.repo = "person/repo"
        self.sha = "f" * 64
        self.run = {
            "id": 31,
            "repository": {"full_name": self.repo, "id": 7},
            "head_repository": {"full_name": self.repo, "id": 7},
            "head_sha": self.sha,
            "path": ".github/workflows/build.yml",
            "event": "push",
            "head_branch": "main",
            "status": "completed",
            "conclusion": "success",
        }
        self.artifacts = [
            {
                "id": i,
                "name": f"scrinium-bib-{os}-x64",
                "expired": False,
                "size_in_bytes": 100,
                "digest": "sha256:" + "a" * 64,
                "workflow_run": {
                    "id": 31,
                    "head_sha": self.sha,
                    "head_branch": "main",
                    "repository_id": 7,
                    "head_repository_id": 7,
                },
            }
            for i, os in enumerate(["linux", "windows"], start=42)
        ]

    def test_tag_requires_exact_version_and_ancestor(self):
        validate_tag("v1.2.3-rc.1", "1.2.3-rc.1", self.sha, self.sha)
        for name, base in [("v1.2.4", self.sha), ("v1.2.3", "a" * 64)]:
            with self.assertRaises(ValueError):
                validate_tag(name, "1.2.3", self.sha, base)

    def test_only_the_same_main_push_can_supply_binaries(self):
        self.assertTrue(eligible(self.run, self.repo, self.sha))
        for key, value in [
            ("event", "workflow_dispatch"),
            ("event", "pull_request"),
            ("head_branch", "feature"),
            ("head_sha", "a" * 64),
            ("status", "in_progress"),
            ("conclusion", "failure"),
            ("repository", {"full_name": "other/repo"}),
            ("head_repository", {"full_name": "other/repo"}),
            ("path", ".github/workflows/other.yml"),
        ]:
            with self.subTest(key=key, value=value):
                self.assertFalse(eligible(self.run | {key: value}, self.repo, self.sha))

    def jobs(self):
        jobs = [
            {"name": name, "conclusion": "success"}
            for name in [
                "changes",
                "checks",
                "package (linux)",
                "package (windows)",
                "linux (22.04)",
                "linux (24.04)",
                "windows",
            ]
        ]
        jobs.append({"name": "publish", "conclusion": "skipped"})
        return jobs

    def test_skipped_or_missing_jobs_force_a_rebuild(self):
        jobs = self.jobs()
        self.assertTrue(complete(jobs))
        for i in range(len(jobs) - 1):
            self.assertFalse(complete(jobs[:i] + jobs[i + 1 :]))
            self.assertFalse(
                complete(
                    jobs[:i] + [jobs[i] | {"conclusion": "skipped"}] + jobs[i + 1 :]
                )
            )

    @patch("ci_release.api")
    def test_release_and_dry_runs_use_the_same_selection(self, api):
        for mode, expected in [
            ("release", (31, [42, 43])),
            ("reuse", (31, [42, 43])),
            ("fallback", (None, [])),
        ]:
            api.side_effect = [
                {"workflow_runs": [self.run]},
                {"jobs": self.jobs()},
                {"artifacts": self.artifacts},
            ]
            self.assertEqual(select(self.repo, self.sha, mode), expected)

    @patch("ci_release.api")
    def test_incomplete_runs_cannot_combine_their_artifacts(self, api):
        api.side_effect = [
            {"workflow_runs": [self.run, self.run | {"id": 32}]},
            {"jobs": self.jobs()},
            {"artifacts": self.artifacts[:1]},
            {"jobs": self.jobs()},
            {
                "artifacts": [
                    self.artifacts[1]
                    | {"workflow_run": self.artifacts[1]["workflow_run"] | {"id": 32}}
                ]
            },
        ]
        self.assertEqual(select(self.repo, self.sha, "release"), (None, []))

    @patch("ci_release.api", return_value={"workflow_runs": []})
    def test_missing_main_run_is_expected_only_for_release_or_fallback(self, _api):
        self.assertEqual(select(self.repo, self.sha, "release"), (None, []))
        with self.assertRaises(ValueError):
            select(self.repo, self.sha, "reuse")

    def test_only_both_unexpired_artifacts_can_be_reused(self):
        self.assertEqual(artifact_ids(self.run, self.artifacts), [42, 43])
        self.assertFalse(artifact_ids(self.run, []))
        self.assertFalse(artifact_ids(self.run, self.artifacts[1:]))
        self.artifacts[0]["expired"] = True
        self.assertFalse(artifact_ids(self.run, self.artifacts))

    def test_mismatched_provenance_or_invalid_digest_must_stop(self):
        linux, windows = self.artifacts
        for replacement in [
            {"digest": ""},
            {"size_in_bytes": 0},
            {"workflow_run": linux["workflow_run"] | {"head_sha": "a" * 64}},
            {"workflow_run": linux["workflow_run"] | {"id": 32}},
            {"workflow_run": linux["workflow_run"] | {"head_repository_id": 8}},
        ]:
            with self.assertRaises(ValueError):
                artifact_ids(self.run, [linux | replacement, windows])
        with self.assertRaises(ValueError):
            artifact_ids(self.run, [linux, windows, linux])


if __name__ == "__main__":
    unittest.main()
