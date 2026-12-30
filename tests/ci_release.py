"""Select an immutable pair of tested artifacts, or request the full CI path."""

import json
import os
import re
import subprocess
import tomllib
from pathlib import Path

JOBS = {
    "changes",
    "checks",
    "package (linux)",
    "package (windows)",
    "linux (22.04)",
    "linux (24.04)",
    "windows",
}
ARTIFACTS = ("scrinium-bib-linux-x64", "scrinium-bib-windows-x64")


def validate_tag(tag, version, sha, merge_base):
    if (
        not re.fullmatch(r"\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?", version)
        or tag != f"v{version}"
    ):
        raise ValueError("Tag does not match the dist-workspace.toml release version")
    if merge_base != sha:
        raise ValueError("Tag commit is not on main")


def eligible(run, repo, sha):
    return (
        run["repository"]["full_name"] == repo
        and (run.get("head_repository") or {}).get("full_name") == repo
        and run["event"] == "push"
        and run["path"] == ".github/workflows/build.yml"
        and run["head_branch"] == "main"
        and run["head_sha"] == sha
        and run["status"] == "completed"
        and run["conclusion"] == "success"
    )


def complete(jobs):
    return JOBS <= {job["name"] for job in jobs if job["conclusion"] == "success"}


def artifact_ids(run, artifacts):
    ids = {}
    for artifact in artifacts:
        name = artifact["name"]
        if name not in ARTIFACTS or artifact["expired"]:
            continue
        source = artifact["workflow_run"]
        if (
            name in ids
            or source["id"] != run["id"]
            or source["head_sha"] != run["head_sha"]
            or source["head_branch"] != "main"
            or source["repository_id"] != run["repository"]["id"]
            or source["head_repository_id"] != run["repository"]["id"]
            or artifact["size_in_bytes"] <= 0
            or not re.fullmatch("sha256:[0-9a-f]{64}", artifact.get("digest") or "")
        ):
            raise ValueError(f"Invalid provenance or digest for {name}")
        ids[name] = artifact["id"]
    return [ids[name] for name in ARTIFACTS] if len(ids) == len(ARTIFACTS) else []


def api(path):
    return json.loads(subprocess.check_output(["gh", "api", path]))


def select(repo, sha, mode):
    query = f"branch=main&event=push&head_sha={sha}&status=success"
    runs = api(f"repos/{repo}/actions/workflows/build.yml/runs?{query}")
    for run in runs["workflow_runs"]:
        if not eligible(run, repo, sha):
            continue
        url = f"repos/{repo}/actions/runs/{run['id']}"
        if not complete(api(f"{url}/jobs?per_page=100")["jobs"]):
            continue
        # Dry runs can simulate an empty artifact store without deleting anything.
        artifacts = (
            []
            if mode == "fallback"
            else api(f"{url}/artifacts?per_page=100")["artifacts"]
        )
        ids = artifact_ids(run, artifacts)
        if ids:
            return run["id"], ids
    if mode == "reuse":
        raise ValueError("Dry run expected a reusable build of main")
    return None, []


def main():
    repo = os.environ["GITHUB_REPOSITORY"]
    if os.environ["GITHUB_EVENT_NAME"] == "push":
        mode = "release"
        sha = os.environ["GITHUB_SHA"]
        version = tomllib.loads(
            Path("dist-workspace.toml").read_text(encoding="utf-8")
        )["package"]["version"]
        base = api(f"repos/{repo}/compare/{sha}...main")["merge_base_commit"]["sha"]
        validate_tag(os.environ["GITHUB_REF_NAME"], version, sha, base)
    else:
        mode = os.environ["RELEASE_TEST"]
        sha = api(f"repos/{repo}/commits/main")["sha"]
    run_id, ids = select(repo, sha, mode)
    if run_id:
        print(f"Reusing tested artifacts {ids} from main {sha}, run {run_id}")
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            print(f"source={run_id}", file=output)
            print(f"ids={','.join(map(str, ids))}", file=output)
    else:
        print(f"No complete artifacts available for main {sha}. Running full CI.")


if __name__ == "__main__":
    main()
