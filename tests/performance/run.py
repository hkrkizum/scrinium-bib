"""Prepare, measure serially and report verified performance scenarios."""

import argparse
import json
import os
import platform
import re
import subprocess
import sys
from datetime import UTC, datetime
from pathlib import Path
from tempfile import mkdtemp
from time import monotonic, time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ci_performance import CASES
from performance.metrics import comparison, distribution, evaluate, valid
from performance.scenarios import Failure, measure, prepare, soak

QUICK = ["L01", "L02", "L03"]
MEMORY = QUICK + ["M01-docx", "M01-odt", "M02"]
STRESS = ["S01", "S02", "S03"]
PLANS = {
    "quick": QUICK,
    "lifecycle": QUICK,
    "memory": MEMORY,
    "standard": MEMORY + ["Q01", "Q02", "Q03", "Q04"],
    "allocation": ["A01"],
    "stress": STRESS,
    "soak": ["T01"],
    "weekly": STRESS + ["A01", "T01"],
    "diagnose": [],
}
LIMITS = {"quick": 270, "weekly": 10020, "soak": 7800}
BASELINES = Path(__file__).with_name("baselines.json")


def plan(suite, case="L03"):
    if suite not in PLANS or case not in CASES:
        raise ValueError("unknown_scenario")
    if suite == "diagnose":
        return ["control", *(c for c in MEMORY if c.startswith(case)), "A01"]
    return PLANS[suite]


def root():
    return Path(os.environ.get("SCRINIUM_PERF_OUT", "target/performance"))


def write(path, data):
    scratch = path.with_suffix(".tmp")
    scratch.write_text(json.dumps(data, allow_nan=False, separators=(",", ":")) + "\n")
    scratch.replace(path)


def version(*cmd):
    try:
        return subprocess.check_output(
            cmd, text=True, stderr=subprocess.DEVNULL
        ).strip()
    except (OSError, subprocess.CalledProcessError):
        return None


def begin(suite, selection):
    cases = plan(suite, selection)
    root().mkdir(parents=True, exist_ok=True)
    folder = Path(mkdtemp(prefix="run-", dir=root()))
    cpu = platform.processor()
    if Path("/proc/cpuinfo").exists():
        cpu = next(
            (
                s.partition(":")[2].strip()
                for s in Path("/proc/cpuinfo").read_text().splitlines()
                if s.startswith("model name")
            ),
            cpu,
        )
    manifest = {
        "schema_version": 1,
        "measurement_version": 1,
        "commit": version("git", "rev-parse", "HEAD"),
        "suite": suite,
        "run": folder.name,
        "run_id": os.environ.get("GITHUB_RUN_ID", folder.name),
        "attempt": os.environ.get("GITHUB_RUN_ATTEMPT", "1"),
        "timestamp": datetime.now(UTC).isoformat(),
        "platform": f"{platform.system()}-{platform.machine()}",
        "cpu": cpu or None,
        "image": os.environ.get("ImageVersion"),
        "rustc": version("rustc", "--version"),
        "runner": "ubuntu-24.04"
        if os.environ.get("GITHUB_ACTIONS") == "true"
        else "local",
        "cases": cases,
        "selection": selection,
    }
    write(folder / "manifest.json", manifest)
    write(root() / "latest.json", {"run": folder.name})
    return manifest


def save(manifest, case, data, elapsed):
    write(
        root() / manifest["run"] / f"{case}.json",
        {"run": manifest["run"], "case": case, "elapsed_s": elapsed, "data": data},
    )


def repetitions(suite):
    if suite in ("quick", "lifecycle"):
        return 4, 1
    return (32 if suite == "diagnose" else 16), 60


def conditions(manifest, case):
    fixtures = {
        "Q01": "standard-1k-10k-100k-styles-100k",
        "Q02": "library-100k",
        "S01": "endnote-1000",
        "Q03": "pdf-research",
        "Q04": "fixed-128-129-257",
        "S03": "rich-skew-100k",
        "A01": "standard-1k",
    }
    return {
        "measurement_version": manifest["measurement_version"],
        "case": case,
        "fixture": fixtures.get(case, case) + "-v1",
        "seed": 17 if case in ("Q01", "S03", "A01") else None,
        "platform": manifest["platform"],
        "cpu": manifest.get("cpu"),
        "runner": manifest["runner"],
        "profile": {
            "Q01": "release+debug-styles",
            "S03": "release+debug-tests",
            "A01": "release+heap",
        }.get(case, "debug"),
        "workers": 1,
        "display": "Xvfb-1602x911x24-software"
        if case in MEMORY + ["Q02", "control", "T01"]
        else None,
        "cache": "fresh-fixture",
        "cycles": repetitions(manifest["suite"])[0] if case in MEMORY else None,
    }


def checks(case, data, cycles):
    if data.get("error"):
        return {"status": data["error"], "reason": data["reason"]}
    if data.get("correct") is False:
        return {"status": "fail", "reason": "unexpected_result"}
    if case == "control" and data["duration_seconds"] < 10:
        raise ValueError("incomplete_control")
    if case in MEMORY or case == "control":
        result = evaluate(data, 4 if case == "control" else cycles)
        if result["status"] not in ("fail", "error"):
            if not data["samples_ms"]:
                raise ValueError("missing_timing")
            if not all(
                valid(data.get(stage, {}).get("anon_bytes"))
                for stage in ("first", "steady", "after_idle")
            ) or not valid(data.get("after_idle", {}).get("peak_sampled_anon_bytes")):
                raise ValueError("missing_memory_stages")
        return result
    if case == "T01":
        stats = soak(data)
        if (
            data["resources"]["owned_workers_after_deadline"]
            or data["resources"]["remaining_subscriptions"]
        ):
            return {"status": "fail", "reason": "resource_after_deadline"}
        return {"status": "pass", "reason": "soak_verified", "soak": stats}
    if case in ("Q01", "S03"):
        if (
            len(data["measurements"]) != (3 if case == "Q01" else 2)
            or not data["samples_ms"]
        ):
            raise ValueError("missing_workload")
        if case == "Q01" and len(data["styles"]) != 16:
            raise ValueError("missing_styles")
    if case == "Q02":
        for key in ("Elm", "Waterfall", "scroll"):
            if len(data["samples_ms"][key]) < 30:
                raise ValueError("insufficient_screen_samples")
        if data["rows"] != 100000 or not valid(data["startup_ms"]):
            raise ValueError("missing_screen_observation")
    required = {
        "Q02": ["rows", "statements", "db_ms"],
        "Q03": ["hashes", "pdf_bytes", "analysis_runs"],
        "Q04": ["model_starts", "cache_hits", "retries"],
        "S02": ["bytes_copied"],
    }
    if any(not valid(data["counters"][key]) for key in required.get(case, [])):
        raise ValueError("missing_counter")
    if case == "S01" and (
        data["checks"] != 6
        or data["counters"]["rows"] != 1000
        or data["counters"]["committed"] != 317
    ):
        raise ValueError("missing_recovery")
    if case == "A01":
        heap = data["allocation"]
        if (
            not heap["top"]
            or heap["overflow"] != 0
            or not all(
                valid(heap[k])
                for k in (
                    "before_bytes",
                    "after_bytes",
                    "before_blocks",
                    "after_blocks",
                    "allocations",
                )
            )
            or not 0 < heap["peak_bytes"] <= heap["allocated_bytes"]
            or heap["after_bytes"] > heap["peak_bytes"]
        ):
            raise ValueError("allocation_unavailable")
    return {"status": "pass", "reason": "operation_verified"}


def score(manifest, case, record, baselines):
    if (
        record["run"] != manifest["run"]
        or record["case"] != case
        or not valid(record["elapsed_s"])
    ):
        raise ValueError("stale_measurement")
    data = record["data"]
    key = conditions(manifest, case)
    result = checks(case, data, key["cycles"])
    if result["status"] not in ("pass", "warn", "error", "fail"):
        raise ValueError("invalid_status")
    summary = {
        **key,
        **result,
        "elapsed_s": round(record["elapsed_s"], 3),
        "cycles_requested": key["cycles"],
        "timings": {},
    }
    for name in (
        "cycles_completed",
        "resources",
        "counters",
        "after_last_idle_app_mib",
        "startup_ms",
        "duration_seconds",
        "allocation",
        "library_anon_mib",
        "preview_anon_mib",
        "idle_anon_mib",
    ):
        if name in data:
            summary[name] = data[name]
    for name, samples in data.get("samples_ms", {}).items():
        row = distribution(samples)
        row.update(comparison(row, key, baselines.get(case, {}).get(name)))
        if "." in name:
            group, _, metric = name.rpartition(".")
            if group in data.get("measurements", {}):
                block = data["measurements"][group]
                row["first_ms"] = block["first_ms"][metric]
                row["rows"] = block["rows"][metric]
        if name in data.get("first_ms", {}):
            row["first_ms"] = data["first_ms"][name]
        summary["timings"][name] = row
    if "after_idle" in data and result["status"] in ("pass", "warn"):
        summary["peak_sampled_anon_mib"] = round(
            data["after_idle"]["peak_sampled_anon_bytes"] / 2**20, 3
        )
        summary["after_last_idle_app_mib"] = round(
            data["after_idle"]["anon_bytes"] / 2**20, 3
        )
        for stage in ("first", "steady"):
            summary[stage + "_anon_mib"] = round(data[stage]["anon_bytes"] / 2**20, 3)
    if "measurements" in data:
        summary["setup_ms"] = {
            k: {m: v["first_ms"][m] for m in ("seed", "build_index")}
            for k, v in data["measurements"].items()
        }
    statuses = {item["status"] for item in summary["timings"].values()}
    timing = (
        "warn" if "warn" in statuses else "ok" if "ok" in statuses else "not_comparable"
    )
    if timing == "warn" and result["status"] == "pass":
        summary.update(status="warn", reason="median_regression")
    summary["timing_comparison"] = timing
    return summary


def render(rows):
    body = [
        "## Scrinium Bib performance",
        "",
        "| Case | Status | Cycles | Wall s | RssAnon pattern | First / steady / sampled peak / idle (MiB) | Workers / subscriptions | Timing | Reason |",
        "|---|---|---:|---:|---|---|---|---|---|",
    ]
    timings = []
    for row in rows:
        case = row["case"]
        memory = row.get("memory", {})
        resources = row.get("resources", {})
        cells = [
            case,
            row["status"],
            row.get("cycles_completed", "-"),
            row.get("elapsed_s", "-"),
            memory.get("pattern", "-"),
            " / ".join(
                str(row.get(k, "-"))
                for k in (
                    "first_anon_mib",
                    "steady_anon_mib",
                    "peak_sampled_anon_mib",
                    "after_last_idle_app_mib",
                )
            )
            if "first_anon_mib" in row
            else "-",
            f"{resources.get('owned_workers_after_deadline', '-')} / {resources.get('remaining_subscriptions', '-')}",
            row.get("timing_comparison", "-"),
            row["reason"],
        ]
        body.append("| " + " | ".join(map(str, cells)) + " |")
        for name, values in row.get("timings", {}).items():
            delta = values.get("delta_ms")
            diff = "-" if delta is None else f"{delta:+.3f}"
            p95 = f"{values['p95_ms']:.3f}" + (
                "*" if values["p95_reference_only"] else ""
            )
            timings.append(
                f"| {case} / {name} | {values['n']} | {values['median_ms']:.3f} | {p95} | {diff} | {values['status']} |"
            )
    cmd = "mise run perf:" + rows[0]["suite"]
    if rows[0]["suite"] == "diagnose":
        cmd = (
            'with-env { SCRINIUM_PERF_CASE: "'
            + rows[0]["selection"]
            + '" } { '
            + cmd
            + " }"
        )
    body += [
        "",
        f"Reproduce with `{cmd}` in the desktop shell.",
        "",
        "* p95 for n < 30 is descriptive only. Screen times include polling. RSS growth alone does not establish a leak.",
    ]
    if timings:
        body += [
            "",
            "<details><summary>Timings (ms)</summary>",
            "",
            "| Case / stage | n | Median | p95 | Median change | Comparison |",
            "|---|---:|---:|---:|---:|---|",
            *timings,
            "",
            "</details>",
        ]
    return "\n".join(body)


def reviewed():
    # Only reviewable, distinct published runs may populate a threshold.
    data = json.loads(BASELINES.read_text())
    for case, metrics in data.items():
        for base in metrics.values():
            sources = base["sources"]
            values = base["medians_ms"]
            if not (
                len(sources) == len(values) >= 5
                and all(map(valid, values))
                and base["conditions"]["case"] == case
                and base["conditions"]["runner"] == "ubuntu-24.04"
                and isinstance(base["conditions"].get("cpu"), str)
                and base["conditions"]["cpu"].strip()
                and valid(base.get("absolute_ms", 5))
                and valid(base.get("relative", 0.2))
                and len({s["url"] for s in sources}) == len(sources)
                and all(
                    re.fullmatch(
                        r"https://github[.]com/hkrkizum/scrinium-bib/actions/runs/[1-9][0-9]*",
                        s["url"],
                    )
                    and re.fullmatch(r"[a-f0-9]{40}(?:[a-f0-9]{24})?", s["commit"])
                    for s in sources
                )
            ):
                raise ValueError("invalid_reference_runs")
    return data


def publish(rows):
    summary = render(rows)
    if "GITHUB_STEP_SUMMARY" in os.environ:
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as out:
            print(summary, file=out)
    else:
        print(summary.split("<details>")[0])
    for row in rows:
        if row["status"] == "warn":
            print(f"::warning::{row['case']} {row['reason']}")
        # Preserve warnings first if a future fixture introduces many more series.
        compact = dict(row)
        limit = 120000 if row["case"] in ("Q01", "S03") else 130000 // len(rows)

        def encoding(compact=compact):
            return "PERF_RESULT " + json.dumps(
                compact, separators=(",", ":"), allow_nan=False
            )

        if len(encoding()) > limit:
            timings = compact["timings"]
            compact["timings"] = {}
            compact["total_metrics"] = len(timings)
            for name, metric in sorted(
                timings.items(), key=lambda kv: kv[1]["status"] != "warn"
            ):
                compact["timings"][name] = metric
                if len(encoding()) > limit:
                    del compact["timings"][name]
                    break
        line = encoding()
        if len(line) > limit:
            raise ValueError("summary_too_large")
        print(line)


def report():
    latest = json.loads((root() / "latest.json").read_text())["run"]
    if not re.fullmatch(r"run-[a-zA-Z0-9_-]+", latest):
        raise ValueError("invalid_run")
    directory = root() / latest
    manifest = json.loads((directory / "manifest.json").read_text())
    cases = manifest["cases"]
    if (
        not cases
        or cases != plan(manifest["suite"], manifest["selection"])
        or manifest["run"] != latest
    ):
        raise ValueError("incomplete_plan")
    baselines = reviewed()
    rows = []
    for case in cases:
        try:
            result = score(
                manifest,
                case,
                json.loads((directory / f"{case}.json").read_text()),
                baselines,
            )
        except FileNotFoundError:
            result = {"status": "error", "reason": "missing_measurement"}
        except (ValueError, KeyError, IndexError, TypeError, AttributeError, OSError):
            result = {"status": "error", "reason": "invalid_measurement"}
        rows.append({**manifest, "case": case, **result})
    write(directory / "summary.json", rows)
    publish(rows)
    return int(any(row["status"] in ("error", "fail") for row in rows))


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["prepare", "report", *PLANS])
    parser.add_argument("suite", nargs="?", choices=PLANS)
    args = parser.parse_args(argv)
    selected = os.environ.get("SCRINIUM_PERF_CASE", "L03")
    if args.action == "report":
        return report()
    if args.action == "prepare":
        prepare(
            plan(args.suite, selected), summary=os.environ.get("GITHUB_STEP_SUMMARY")
        )
        return 0
    suite = args.action
    manifest = begin(suite, selected)
    if os.environ.get("SCRINIUM_PERF_PREPARED") != "1":
        try:
            prepare(manifest["cases"])
        except (OSError, subprocess.SubprocessError):
            return report()
    seconds = LIMITS.get(suite, 2580)
    if start_utc := os.environ.get("SCRINIUM_PERF_STARTED_UTC"):
        # Includes setup and cache misses. Leave ten minutes for weekly cleanup.
        budget = {"weekly": 230, "quick": 28}.get(suite, 85) * 60
        seconds = min(seconds, budget - max(0, time() - int(start_utc)))
    deadline = monotonic() + seconds
    for case in manifest["cases"]:
        print(f"Measuring {case}", flush=True)
        start = monotonic()
        try:
            data = measure(case, *repetitions(suite), deadline)
        except Failure:
            data = {"error": "fail", "reason": "operation_failed"}
        except (TimeoutError, subprocess.TimeoutExpired):
            data = {"error": "error", "reason": "time_limit"}
        except (
            OSError,
            subprocess.SubprocessError,
            ValueError,
            IndexError,
            TypeError,
            KeyError,
        ) as exc:
            data = {"error": "error", "reason": type(exc).__name__}
        save(manifest, case, data, monotonic() - start)
    return 0 if os.environ.get("SCRINIUM_PERF_DEFER_REPORT") == "1" else report()


def entry(argv):
    try:
        return main(argv)
    except (OSError, KeyError, TypeError, ValueError):
        print("::error::Performance run missing or invalid")
        if path := os.environ.get("GITHUB_STEP_SUMMARY"):
            with open(path, "a", encoding="utf-8") as out:
                print(
                    "## Scrinium Bib performance\n\n**error** / missing_or_invalid_run. Check setup and the selected suite. No measurements accepted.",
                    file=out,
                )
        return 1


if __name__ == "__main__":
    sys.exit(entry(sys.argv[1:]))
