"""Select the least expensive complete CI path before installing Nix."""

import os
import re
import subprocess
from pathlib import PurePosixPath


def classify(paths):
    level = "docs"
    if not paths:
        return "full"
    for name in paths:
        path = PurePosixPath(name)
        if name in {"README.md", "AGENTS.md"} or (
            name.startswith("docs/") and path.suffix in {".md", ".png", ".bib", ".qmd"}
        ):
            continue
        # No isolated benchmark is part of the shipped executable.
        if name.startswith(
            ("crates/docx-compare/", "crates/pdf-compare/", "crates/inference-compare/")
        ):
            if level in ("docs", "core"):
                level = "compare"
            continue
        shared = re.fullmatch(
            r"crates/reference-(application|domain|cli|import|storage|citation|services)/(src|tests)/.+\.rs",
            name,
        )
        if shared and (shared[1] == "cli" or shared[2] == "tests"):
            if level == "docs":
                level = "core"
        # The desktop app is a separate consumer of all shared libraries.
        elif (
            shared
            or re.fullmatch(r"crates/scrinium-bib/(src|tests)/.+\.rs", name)
            or re.fullmatch(
                r"crates/reference-(pdf|word|word-docx|runtime|inference)/(src|tests)/.+\.rs",
                name,
            )
            or name.startswith("tests/performance/")
            or name
            in {
                "tests/test_performance.py",
                "tests/test_perf_driver.py",
                "tests/test_perf_baseline.py",
                "tests/bench_word_many.py",
                "tests/test_desktop_metrics.py",
                "tests/bench_library_screen.py",
                "tests/bench_word_screen.py",
                "tests/ci_performance.py",
                "tests/test_ci_performance.py",
            }
            or re.fullmatch(r"tests/test_(.+_e2e|word_.+|odt_drafts)\.py", name)
        ):
            level = "desktop"
        else:
            return "full"
    return level


def scope(event, ref, base, directory=".", *, last_commit=False):
    if ref.startswith("refs/tags/"):
        return "full"
    if event == "workflow_dispatch" and last_commit:
        base = "HEAD^"
    elif event not in {"pull_request", "push"} or not re.fullmatch(
        r"[0-9a-f]{40}([0-9a-f]{24})?", base
    ):
        return "full"
    # Compare the tested merge tree against the PR base. Never hide the
    # source of a rename, nor rely on a truncated list from the event API.
    diff = subprocess.run(
        ["git", "diff", "--name-only", "--no-renames", "-z", base, "HEAD", "--"],
        cwd=directory,
        capture_output=True,
        check=False,
    )
    if diff.returncode:
        return "full"
    paths = [os.fsdecode(p) for p in diff.stdout.split(b"\0") if p]
    level = classify(paths)
    sources = [p for p in paths if "/src/" in p and p.endswith(".rs")]
    if level == "desktop" and sources:
        # Inspect both trees so removing a platform-specific module is covered.
        # Only a clean no-match (exit 1) permits skipping the cross-build.
        try:
            found = subprocess.run(
                [
                    "git",
                    "--literal-pathspecs",
                    "grep",
                    "-qwE",
                    "windows|unix|target_os|target_family",
                    base,
                    "HEAD",
                    "--",
                    *sources,
                ],
                cwd=directory,
                check=False,
            )
        except OSError:
            return "full"
        if found.returncode != 1:
            return "full"
    return level


if __name__ == "__main__":
    selected = scope(
        os.environ["GITHUB_EVENT_NAME"],
        os.environ["GITHUB_REF"],
        os.environ.get("BASE_SHA", ""),
        last_commit=os.environ.get("LAST_COMMIT") == "true",
    )
    print(f"Selected CI scope: {selected}")
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        print(f"scope={selected}", file=output)
