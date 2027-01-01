"""Regressions for workflow changesets, including ref and rename boundaries."""

import os
import subprocess
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from ci_scope import classify, scope


class Scope(unittest.TestCase):
    def test_lanes(self):
        docs = [
            "README.md",
            "docs/writing-ja.md",
            "docs/images/test.png",
            "docs/examples/forest.bib",
        ]
        self.assertEqual(classify(docs), "docs")
        self.assertEqual(classify(docs + ["crates/reference-cli/src/main.rs"]), "core")
        self.assertEqual(
            classify(docs + ["crates/reference-domain/tests/keys.rs"]), "core"
        )
        self.assertEqual(
            classify(["crates/reference-services/tests/public.rs"]), "core"
        )
        for file in [
            "crates/reference-domain/src/lib.rs",
            "crates/reference-storage/src/advanced.rs",
            "crates/scrinium-bib/src/main.rs",
            "crates/reference-pdf/src/lib.rs",
            "crates/reference-runtime/src/services/renderer.rs",
            "crates/reference-inference/src/rten.rs",
            "crates/reference-services/src/lib.rs",
            "tests/test_word_drafts.py",
            "crates/reference-word-docx/src/draft.rs",
        ]:
            with self.subTest(file=file):
                self.assertEqual(
                    classify([file, *docs, "crates/reference-cli/src/main.rs"]),
                    "desktop",
                )

    def test_comparisons_do_not_package_the_application(self):
        for path in [
            "crates/docx-compare/src/bin/wordcraft.rs",
            "crates/pdf-compare/test-pdfium.nu",
            "crates/docx-compare/test_compare.py",
            "crates/pdf-compare/Cargo.lock",
            "crates/inference-compare/src/input.rs",
        ]:
            with self.subTest(path=path):
                self.assertEqual(classify([path, "README.md"]), "compare")
                self.assertEqual(
                    classify([path, "crates/reference-cli/src/main.rs"]), "compare"
                )
                gui = "crates/scrinium-bib/src/main.rs"
                self.assertEqual(classify([gui, path]), "desktop")
                self.assertEqual(classify([path, gui]), "desktop")
                self.assertEqual(classify([path, "Cargo.toml"]), "full")

    def test_uncertain_changes_require_all_platforms(self):
        self.assertEqual(classify([]), "full")
        for file in [
            "crates/scrinium-bib/Cargo.lock",
            "Cargo.toml",
            "flake.nix",
            "tests/test_distribution.py",
            "crates/reference-domain/build.rs",
            "crates/scrinium-bib/build.rs",
            "crates/scrinium-bib/src/manifest.xml",
            "docs/other.py",
            "tests/test_linux_startup.py",
            ".github/actions/setup/action.yml",
            "unknown",
            "crates/reference-new/src/main.rs",
            "tests/other.py",
        ]:
            with self.subTest(file=file):
                self.assertEqual(classify(["README.md", file]), "full")

    def test_compare_and_safe_fallbacks(self):
        with TemporaryDirectory() as tmp:
            env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
            env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")

            # Linked worktree hooks export an absolute GIT_DIR. Keep scope()
            # and the fixture commands on the same temporary repository.
            self.enterContext(patch.dict(os.environ, env, clear=True))

            def git(*args):
                return (
                    subprocess.check_output(
                        [
                            "git",
                            "-c",
                            "user.name=CI",
                            "-c",
                            "user.email=ci@example.invalid",
                            "-c",
                            "commit.gpgsign=false",
                            *args,
                        ],
                        cwd=tmp,
                    )
                    .decode()
                    .strip()
                )

            git("init", "-q")

            def commit(name):
                git("add", ".")
                git("commit", "-qm", name)
                return git("rev-parse", "HEAD")

            readme = Path(tmp, "README.md")
            readme.write_text("guide")
            Path(tmp, "Cargo.lock").write_text("lock")
            base = commit("before")
            readme.write_text("edit")
            commit("docs")
            branch = "refs/heads/main"
            self.assertEqual(scope("push", branch, base, tmp), "docs")
            self.assertEqual(
                scope("pull_request", "refs/pull/1/merge", base, tmp), "docs"
            )
            self.assertEqual(scope("push", "refs/tags/v1.0", base, tmp), "full")
            self.assertEqual(scope("workflow_dispatch", branch, base, tmp), "full")
            self.assertEqual(
                scope("workflow_dispatch", branch, base, tmp, last_commit=True), "docs"
            )
            for bad in ["", "0" * 64, "--stat", "deadbeef" * 8]:
                self.assertEqual(scope("push", branch, bad, tmp), "full")
            Path(tmp, "docs").mkdir()
            Path(tmp, "Cargo.lock").rename(Path(tmp, "docs/guide.md"))
            commit("rename")
            readme.write_text("another")
            commit("more docs")
            self.assertEqual(
                scope("pull_request", "refs/pull/2/merge", base, tmp), "full"
            )

            source = Path(tmp, "crates/reference-storage/src/backup.rs")
            source.parent.mkdir(parents=True)
            source.write_text("pub fn save() {}")
            before = commit("add shared code")
            source.write_text("pub fn store() {}")
            plain = commit("rename shared function")
            self.assertEqual(scope("push", branch, before, tmp), "desktop")
            source.write_text('#[cfg(target_os = "windows")]\npub fn store() {}')
            platform = commit("add platform-specific code")
            self.assertEqual(scope("push", branch, plain, tmp), "full")
            source.unlink()
            commit("remove platform-specific code")
            self.assertEqual(scope("push", branch, platform, tmp), "full")


if __name__ == "__main__":
    unittest.main()
