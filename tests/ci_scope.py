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
        if re.fullmatch(
            r"crates/reference-(application|domain|cli|import|storage|citation)/(src|tests)/.+\.rs",
            name,
        ):
            if level == "docs":
                level = "core"
        # The PDF workspace is separate. Draft changes require the GUI round trip.
        elif (
            name.startswith(("tools/gpui-probe/src/", "tools/gpui-probe/tests/"))
            or re.fullmatch(
                r"crates/reference-(pdf|word|word-docx)/(src|tests)/.+\.rs", name
            )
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
    return classify([os.fsdecode(p) for p in diff.stdout.split(b"\0") if p])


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
