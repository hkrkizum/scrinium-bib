"""Build a review candidate from complete, successful main jobs. Never install it."""

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from performance import run
from performance.metrics import valid

REPOSITORY = "hkrkizum/scrinium-bib"


def evidence(log):
    # gh run view prefixes the worker's output with job, step and UTC clock.
    rows = []
    for line in log.splitlines():
        if match := re.search(r"(?:^|\s)PERF_RESULT (\{.*)$", line):
            rows.append(json.loads(match.group(1)))
    return rows


def verify_run(meta, rows):
    run_id = meta["id"]
    url = f"https://github.com/{REPOSITORY}/actions/runs/{run_id}"
    if not (
        type(run_id) is int
        and run_id > 0
        and meta["status"] == "completed"
        and meta["conclusion"] == "success"
        and meta["event"] in {"workflow_dispatch", "schedule"}
        and meta["head_branch"] == "main"
        and meta["path"] == ".github/workflows/performance.yml"
        and meta["head_repository"]["full_name"] == REPOSITORY
        and meta["html_url"] == url
        and re.fullmatch(r"[a-f0-9]{40}(?:[a-f0-9]{24})?", meta["head_sha"])
    ):
        raise ValueError("not a successful main Performance run")
    suite = rows[0]["suite"] if rows else None
    if suite not in {"standard", "weekly"} or [r["case"] for r in rows] != run.plan(
        suite
    ):
        raise ValueError("missing, duplicated or unexpected measurements")
    cpu = rows[0].get("cpu")
    if not isinstance(cpu, str) or not cpu.strip():
        raise ValueError("missing runner CPU")
    for row in rows:
        case = row["case"]
        expected = run.conditions(
            {
                "suite": suite,
                "runner": "ubuntu-24.04",
                "cpu": cpu,
                "platform": "Linux-x86_64",
                "measurement_version": 1,
            },
            case,
        )
        if not (
            row["status"] in {"pass", "warn"}
            and row["schema_version"] == 1
            and row["cases"] == run.plan(suite)
            and row["suite"] == suite
            and row["commit"] == meta["head_sha"]
            and row["run_id"] == str(run_id)
            and row["attempt"] == str(meta["run_attempt"])
            and all(row[k] == v for k, v in expected.items())
            and row.get("total_metrics", len(row["timings"])) == len(row["timings"])
            and all(
                valid(t["median_ms"]) and type(t["n"]) is int and t["n"] > 0
                for t in row["timings"].values()
            )
        ):
            raise ValueError(f"invalid or incomparable measurement: {run_id} {case}")
    return {"commit": meta["head_sha"], "url": url}, rows


MIN_RUNS = 5


def series_by_metric(verified):
    seen = set()
    groups = {}
    for source, rows in verified:
        if source["url"] in seen:
            raise ValueError("a repeated run is not an independent sample")
        seen.add(source["url"])
        for row in rows:
            case = row["case"]
            key = run.conditions(row, case)
            for name, values in row["timings"].items():
                series = groups.setdefault(
                    (case, name), {"conditions": key, "medians_ms": [], "sources": []}
                )
                if series["conditions"] != key:
                    raise ValueError("incompatible measurement conditions")
                if (
                    row["status"] != "pass"
                    or not values["median_ms"]
                    or values.get("status") == "warn"
                ):
                    continue
                series["sources"].append(source)
                series["medians_ms"].append(values["median_ms"])
    return groups


def progress(verified):
    """Show collection gaps without producing an installable threshold."""
    result = {}
    for (case, name), series in series_by_metric(verified).items():
        count = len(series["sources"])
        result.setdefault(case, {})[name] = {
            "accepted": count,
            "remaining": max(0, MIN_RUNS - count),
        }
    return result


def reports(verified):
    by_cpu = {}
    for source, rows in verified:
        by_cpu.setdefault(rows[0]["cpu"], []).append((source, rows))
    return {cpu: progress(samples) for cpu, samples in by_cpu.items()}


def candidate(verified):
    result = {}
    for (case, name), series in series_by_metric(verified).items():
        if len(series["sources"]) >= MIN_RUNS:
            result.setdefault(case, {})[name] = series
    return result


def fetch(number):
    api = f"repos/{REPOSITORY}/actions/runs/{number}"
    meta = json.loads(subprocess.check_output(["gh", "api", api]))
    if meta["id"] != number:
        raise ValueError("unexpected run identity")
    log = subprocess.check_output(
        ["gh", "run", "view", str(number), "--repo", REPOSITORY, "--log"], text=True
    )
    return verify_run(meta, evidence(log))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runs", nargs="+", type=int)
    parser.add_argument(
        "--progress",
        action="store_true",
        help="count eligible runs and remaining samples per metric",
    )
    parser.add_argument("--cpu", help="only use this exact runner CPU model")
    args = parser.parse_args()
    verified = [fetch(n) for n in args.runs]
    for source, rows in verified:
        first = rows[0]
        print(
            source["url"], first["suite"], first["cpu"], first["image"], file=sys.stderr
        )
    if args.cpu is not None:
        verified = [item for item in verified if item[1][0]["cpu"] == args.cpu]
        if not verified:
            parser.error("no samples for this CPU")
    if not args.progress and len({rows[0]["cpu"] for _, rows in verified}) > 1:
        parser.error("different CPUs: select one with --cpu or use --progress")
    result = reports(verified) if args.progress else candidate(verified)
    if not args.progress and not result:
        parser.error("no comparable series with five successful runs")
    print(json.dumps(result, allow_nan=False, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
