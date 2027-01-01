"""Serial measurements against isolated synthetic fixtures. No user documents."""

import itertools
import json
import os
import re
import signal
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
from time import monotonic

from performance.metrics import distribution, valid
from performance.observation import phase

APP = ["--manifest-path", "crates/scrinium-bib/Cargo.toml", "--features", "library"]
GUI = [*APP, "--bin", "scrinium-bib"]
RUNTIME = ["--manifest-path", "crates/reference-runtime/Cargo.toml", "--lib"]
CORE = ["-p", "reference-storage"]
CLI = ["--release", "-p", "reference-cli"]
PYTHON = [sys.executable, "-B"]
HERE = Path(__file__).parent


def target(options):
    args = [
        "cargo",
        "metadata",
        "--locked",
        "--no-deps",
        "--format-version",
        "1",
        *options,
    ]
    return Path(json.loads(subprocess.check_output(args))["target_directory"])


def prepare(cases, *, summary=None):
    # Only the explicit CI preparation step supplies a Summary file. The
    # measured run and local/unit tests cannot contribute synthetic timings.
    def record(row):
        if summary:
            print(row, flush=True)
            with open(summary, "a", encoding="utf-8") as output:
                print(row, file=output)

    def compile_group(name, command):
        outcome = "Failed"
        start = monotonic()
        try:
            subprocess.run(command, check=True)
            outcome = "OK"
        finally:
            record(f"| {name} | {monotonic() - start:.1f} | {outcome} |")

    record(
        "### Performance builds\n\n| Component | Elapsed (s) | Result |\n| --- | ---: | --- |"
    )
    build = ["cargo", "build", "--locked"]
    groups = []
    if any(key.startswith(("L", "M", "T")) for key in cases) or "Q02" in cases:
        groups.append(("Desktop (debug)", GUI))
    if any(key in cases for key in ("Q01", "S03", "A01")):
        groups.append(("Reference CLI (release)", CLI))
    if "Q01" in cases:
        groups.append(
            ("Citation example (debug)", [*APP, "--example", "citation_performance"])
        )
    for name, group in groups:
        compile_group(name, build + group)
    # Warm only the test binaries used by this suite. An empty filter must
    # always fail during measurement, even if another case still has tests.
    test_groups = []
    if any(key in cases for key in ("Q03", "Q04", "S02", "S03")):
        test_groups.append(("Runtime tests", RUNTIME))
    storage = []
    if "Q02" in cases:
        storage.append("--lib")
    if "S01" in cases:
        storage.extend(["--test", "transfer", "--test", "attachments"])
    if "S02" in cases:
        storage.extend(["--test", "backup"])
    if storage:
        test_groups.append(("Storage tests", [*CORE, *storage]))
    for name, group in test_groups:
        compile_group(name, ["cargo", "nextest", "run", "--locked", "--no-run", *group])


def require_time(deadline, now, required=0):
    available = deadline - now
    if available <= required:
        raise TimeoutError("insufficient_time")
    return available


class Failure(Exception):
    """Failure of the operation, as distinct from a harness/configuration error."""


def execute(command, deadline, *, include_stderr=False, **env):
    timeout = require_time(deadline, monotonic())
    with subprocess.Popen(
        command,
        start_new_session=True,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        errors="replace",
        env={**os.environ, **env},
    ) as child:
        try:
            output, diagnostics = child.communicate(timeout=timeout)
        except BaseException:
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            child.wait()
            raise
    if child.returncode:
        # Never copy unrestricted stdout, tracebacks or paths into public logs.
        if child.returncode < 0 or any(
            hint in output or hint in diagnostics
            for hint in (
                "AssertionError",
                "unexpected ",
                " FAIL ",
                "panicked at",
                "failed, ",
                "Incomplete selection",
                "Repeated render differs",
            )
        ):
            raise Failure("operation_failed")
        raise ValueError("command_error")
    return output + "\n" + diagnostics if include_stderr else output


def marker(output, case):
    prefix = f"PERF_{case} "
    lines = [
        line.removeprefix(prefix)
        for line in output.splitlines()
        if line.startswith(prefix)
    ]
    if len(lines) != 1:
        raise ValueError("missing_or_duplicate_counters")
    return json.loads(lines[0])


def series(output, count, profile):
    header = f"works={count} seed=17 samples=30 page=50 profile={profile}"
    if header not in output.splitlines():
        raise ValueError("incorrect_fixture")
    cold = {}
    samples = {}
    rows = {}
    for line in output.splitlines():
        if not line.startswith("PERF_SERIES "):
            continue
        record = json.loads(line.removeprefix("PERF_SERIES "))
        key = record["metric"]
        times = record["samples_ms"]
        if (
            key in samples
            or distribution(times)["n"] < 30
            or not valid(record["first_ms"])
            or not valid(record["rows"])
        ):
            raise ValueError("incomplete_series")
        cold[key] = record["first_ms"]
        samples[key] = times
        rows[key] = record["rows"]
    expected = (
        {"scan_and_first_pair", "dismiss_and_next_pair", "drop_scan"}
        if profile == "skew"
        else {"edit_and_search", "page_first", "detail"}
    )
    prefix = "all_ids_" if profile == "skew" else "order_"
    # This is part of fixture v1. A missing search or sort is a failed run,
    # even when all remaining queries produced exactly 30 warm samples.
    count_by_profile = {"standard": 94, "rich": 96, "skew": 9}
    if (
        len(samples) != count_by_profile[profile]
        or not expected.issubset(samples)
        or not any(k.startswith(prefix) for k in samples)
    ):
        raise ValueError("missing_series")
    for key in ("seed", "build_index"):
        value = re.search(rf"^{key}_ms=([0-9.]+)", output, re.MULTILINE)
        if not value:
            raise ValueError("missing_index_measurement")
        cold[key] = float(value[1])
    return {"samples_ms": samples, "first_ms": cold, "rows": rows}


def styles(output):
    result = {}
    expected = {
        f"{style}.{size}.{stage}"
        for style in ("NLM", "APA")
        for size in (1, 10, 100, 1000)
        for stage in ("first", "repeat")
    }
    for line in output.splitlines():
        if not line.startswith(("APA ", "NLM ")):
            continue
        style, size, stage, read, render, total, start, after, peak, warnings = (
            line.split()
        )
        key = f"{style}.{size}.{stage}"
        expected.remove(key)
        result[key] = {
            "read_ms": float(read),
            "render_ms": float(render),
            "total_ms": float(total),
            "warnings": int(warnings),
            "peak_kib": int(peak),
            "start_kib": int(start),
            "after_kib": int(after),
        }
    if expected:
        raise ValueError("missing_citation_result")
    return result


def soak(data):
    trace = data["soak_samples"]
    if (
        data["duration_seconds"] < 7200
        or data["cycles_completed"] < 18
        or len(trace) != 721
    ):
        raise ValueError("short_soak")
    elapsed = [row["elapsed_seconds"] for row in trace]
    if (
        elapsed[0] > 12
        or elapsed[-1] < 7188
        or any(not 0 < b - a <= 15 for a, b in itertools.pairwise(elapsed))
    ):
        raise ValueError("invalid_soak_trace")
    if len({(r["pid"], r["birth"]) for r in trace}) != 1:
        raise ValueError("restarted_soak")
    for sample in trace:
        if sample["phase"] != phase(sample["elapsed_seconds"]) or any(
            not valid(sample[k])
            for k in (
                "operations",
                "cpu_seconds",
                "rss_bytes",
                "anon_bytes",
                "threads",
                "fd",
                "descendants",
            )
        ):
            raise ValueError("invalid_observation")
    completed = [r["operations"] for r in trace]
    if (
        any(completed[:90])
        or any(n != data["cycles_completed"] for n in completed[630:])
        or any(a > b for a, b in itertools.pairwise(completed))
        or any(completed[i + 30] <= completed[i] for i in range(90, 630, 30))
    ):
        raise ValueError("missing_soak_operation")
    return {
        "samples": len(trace),
        "initial_idle_cpu_seconds": trace[89]["cpu_seconds"] - trace[0]["cpu_seconds"],
        "final_idle_cpu_seconds": trace[-1]["cpu_seconds"] - trace[630]["cpu_seconds"],
        "early_idle_anon_bytes": trace[89]["anon_bytes"],
        "late_idle_anon_bytes": trace[-1]["anon_bytes"],
        "fd_change": trace[-1]["fd"] - trace[89]["fd"],
        "thread_change": trace[-1]["threads"] - trace[89]["threads"],
        "peak_sampled_anon_bytes": max(r["anon_bytes"] for r in trace),
    }


def workloads(cli, deadline, profiles):
    timings = {}
    details = {}
    for count, profile in profiles:
        args = [cli, "benchmark", "--rows", str(count)]
        if profile != "standard":
            args.append(f"--{profile}")
        data = series(execute(args, deadline, SCRINIUM_PERF_JSON="1"), count, profile)
        name = f"{profile}.{count}"
        timings.update({f"{name}.{k}": v for k, v in data.pop("samples_ms").items()})
        details[name] = data
    return {"samples_ms": timings, "measurements": details}


def measure(case, cycles, idle, deadline):
    def run(command, **env):
        return execute(command, deadline, **env)

    def tests(group, *names):
        output = ""
        # Select independently: one remaining test cannot mask another missing test.
        for name in names or [None]:
            args = ["-E", f"test({name})"] if name else []
            output += run(
                [
                    "cargo",
                    "nextest",
                    "run",
                    "--locked",
                    *group,
                    "--no-capture",
                    "--no-tests",
                    "fail",
                    *args,
                ],
                include_stderr=True,
                CARGO_TERM_COLOR="never",
            )
        return output

    def desktop_exe():
        return target(APP) / "debug" / "scrinium-bib"

    def cli_exe():
        return target([]) / "release" / "reference-cli"

    if case.startswith("M01-"):
        fmt = case.split("-")[1]
        args = [
            *PYTHON,
            "tests/bench_word_screen.py",
            desktop_exe(),
            "--pages",
            "100",
            "--cycles",
            str(cycles),
            "--saves",
            "1",
            "--idle",
            str(idle),
        ]
        if fmt == "odt":
            args.append("--odt")
        data = json.loads(run(args).strip().splitlines()[-1])
        if (
            data["format"] != fmt
            or data["pages"] != 100
            or data["idle_after_close_s"] != idle
        ):
            raise ValueError("incorrect_preview_fixture")
        data["cycles_completed"] = len(data["app_after_each_close_mib"])
        return data
    if case.startswith("L") or case in ("M02", "T01", "control"):
        args = [*PYTHON, HERE / "desktop.py", desktop_exe()]
        if case == "T01":
            require_time(deadline, monotonic(), 7500)
            args.append(case)
        elif case == "control":
            args.extend(["L03", "--cycles", "4", "--idle", "10", "--control"])
        else:
            args.extend([case, "--cycles", str(cycles), "--idle", str(idle)])
        return json.loads(run(args).strip().splitlines()[-1])
    if case == "Q01":
        data = workloads(
            cli_exe(), deadline, [(n, "standard") for n in (1000, 10000, 100000)]
        )
        data["styles"] = styles(
            run([target(APP) / "debug" / "examples" / "citation_performance"])
        )
        data["samples_ms"].update(
            {f"styles.{k}": [v["total_ms"]] for k, v in data["styles"].items()}
        )
        return data
    if case == "Q02":
        data = json.loads(
            run(
                [
                    *PYTHON,
                    "tests/bench_library_screen.py",
                    desktop_exe(),
                    "--rows",
                    "100000",
                    "--groups",
                    "1",
                    "--samples",
                    "30",
                ]
            )
            .strip()
            .splitlines()[-1]
        )
        data["counters"] = marker(
            tests([*CORE, "--lib"], "viewport_scroll_reuses_batched_queries"), case
        )
        data["samples_ms"]["db_rows_150_50_50"] = [data["counters"]["db_ms"]]
        return data
    if case in ("Q03", "Q04"):
        name = "perf_q03_pdf_analysis" if case == "Q03" else "perf_q04_cache_boundaries"
        return {"counters": marker(tests(RUNTIME, name), case)}
    if case == "S01":
        tests(
            [*CORE, "--test", "transfer"],
            "interrupted_import_recovers_only_committed_lines",
            "endnote_import_accepts_tag_and_collection_writes_between_durable_rows",
            "cancelled_import_resumes_without_duplicating_keys_or_losing_private_edits",
        )
        tests(
            [*CORE, "--test", "attachments"],
            "cleanup_after_commit_keeps_failed_jobs_and_retries",
            "reviewed_replacement_keeps_the_exact_edited_copy_and_can_export_without_overwriting",
        )
        batch = tests(
            [*CORE, "--test", "transfer", "--run-ignored", "only"],
            "perf_resume_large_import",
        )
        counters = marker(batch, case)
        return {
            "checks": 6,
            "counters": counters,
            "samples_ms": {"recovery": [counters["resume_ms"]]},
        }
    if case == "S02":
        tests([*CORE, "--test", "backup"])
        return {
            "counters": marker(
                tests(RUNTIME, "idle_same_day_checks_latest_generation_once"), case
            )
        }
    if case == "S03":
        tests(
            RUNTIME,
            "perf_unresponsive_pdf_worker",
            "perf_large_pdf",
            "perf_stalled_viewport_discards_cancelled_jobs_without_losing_live_work",
            "queued_searches_collapse_in_place_without_losing_or_reordering_writes",
            "cancelled_extraction_does_not_start_a_decoder_or_publish_partial_pages",
        )
        return workloads(cli_exe(), deadline, [(100000, p) for p in ("rich", "skew")])
    if case == "A01":
        with TemporaryDirectory() as root:
            probe = Path(root) / "profile.so"
            run(
                [
                    "cc",
                    "-std=c11",
                    "-Wall",
                    "-Wextra",
                    "-Werror",
                    "-O2",
                    "-fPIC",
                    "-shared",
                    HERE / "allocation.c",
                    "-o",
                    probe,
                    "-ldl",
                ]
            )
            text = run(
                [cli_exe(), "benchmark", "--rows", "1000"],
                include_stderr=True,
                LD_PRELOAD=str(probe),
            )
            return {"allocation": marker(text, case)}
    raise ValueError("unknown_case")
