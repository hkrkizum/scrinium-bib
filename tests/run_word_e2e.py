"""B1-B3 for a registered, disposable Windows trial, or read-only DOCX inspection."""

import argparse
import json
import multiprocessing
import os
import platform
import sys
import tempfile
import time
from functools import partial
from pathlib import Path
from xml.etree import ElementTree as ET

from word_e2e import host, ui
from word_e2e.journey import exercise
from word_e2e.preflight import preflight
from word_e2e.saved import inspect


def _worker(pipe, function, args):
    def record(event):
        pipe.send(("event", event))

    with pipe:
        try:
            result = function(record, *args)
        # Worker boundary: third-party COM exceptions cannot be safely pickled.
        except Exception as error:  # noqa: BLE001
            if isinstance(error, (RuntimeError, TimeoutError)):
                message = str(error)
            elif isinstance(error, ModuleNotFoundError):
                message = f"Install the Windows trial dependencies ({error.name})"
            else:
                # Exception strings from Office and OS APIs can contain private paths.
                message = type(error).__name__
                if hasattr(error, "hresult"):
                    message += f" HRESULT=0x{error.hresult & 0xFFFFFFFF:08X}"
            pipe.send(("error", message))
        else:
            pipe.send(("result", result))


def isolate(function, args, record, seconds):
    """Apply an inactivity deadline even when a COM or UIA call never returns."""
    ctx = multiprocessing.get_context("spawn")
    receiver, sender = ctx.Pipe(duplex=False)
    process = ctx.Process(target=_worker, args=(sender, function, args))
    process.start()
    sender.close()
    try:
        with receiver:
            while receiver.poll(seconds):
                try:
                    kind, value = receiver.recv()
                except EOFError:
                    raise RuntimeError("Test worker stopped unexpectedly") from None
                if kind == "event":
                    record(value)
                    continue
                if kind == "error":
                    raise RuntimeError(value)
                process.join(5)
                if process.exitcode != 0 or kind != "result":
                    raise RuntimeError("Test worker did not exit cleanly")
                return value
            raise RuntimeError(
                "Test worker timed out. Inspect the trial before restarting"
            )
    finally:
        if process.is_alive():
            # This is our Python worker. Never terminate WINWORD or the picker.
            process.terminate()
        process.join(5)
        process.close()


def _action(_record, *args):
    return ui.run_action(*args)


def _live(record, directory, path):
    sys.coinit_flags = 2  # COINIT_APARTMENTTHREADED, before importing pywin32.
    trial = preflight(directory)
    record(
        {
            "stage": "preflight",
            "exe_sha256": trial.exe_sha256,
            "dll_sha256": trial.dll_sha256,
        }
    )

    def invoke(*args):
        outcome = isolate(_action, args, record, 50)
        record({"ui": outcome})

    start = partial(host.launch, trial=trial, invoke=invoke)
    exercise(path, start, inspect, record)


def report(directory, folder):
    started = time.monotonic()
    summary = {
        "status": "FAIL",
        "stage": "preflight",
        "os": platform.platform(),
        "events": [],
    }

    def record(event):
        summary["events"].append(
            {"seconds": round(time.monotonic() - started, 3), **event}
        )
        if "stage" in event:
            summary["stage"] = event["stage"]
            print(event["stage"], flush=True)

    try:
        isolate(_live, (directory, folder / "trial.docx"), record, 90)
        last = summary["events"][-1] if summary["events"] else {}
        if (
            last.get("stage") != "B3.reopened"
            or last.get("result", {}).get("status") != "PASS"
        ):
            raise RuntimeError("No verified restart")
        summary["status"] = "PASS"
    except (RuntimeError, OSError) as error:
        summary["error"] = (
            str(error) if isinstance(error, RuntimeError) else type(error).__name__
        )
    summary["seconds"] = round(time.monotonic() - started, 3)
    (folder / "report.json").write_text(
        json.dumps(summary, indent=2) + "\n", encoding="utf-8"
    )
    failed = int(summary["status"] != "PASS")
    suite = ET.Element(
        "testsuite",
        name="Word",
        tests="1",
        failures=str(failed),
        time=str(summary["seconds"]),
    )
    case = ET.SubElement(
        suite,
        "testcase",
        name="B1-B3",
        classname="Scrinium.Word",
        time=str(summary["seconds"]),
    )
    if failed:
        ET.SubElement(case, "failure", message=summary["stage"]).text = summary["error"]
    ET.ElementTree(suite).write(
        folder / "junit.xml", encoding="utf-8", xml_declaration=True
    )
    print(summary["status"], summary["stage"], summary.get("error", ""))
    return failed


def main(argv=None):
    args = argparse.ArgumentParser(description=__doc__)
    mode = args.add_mutually_exclusive_group(required=True)
    mode.add_argument(
        "--word-e2e",
        action="store_true",
        help="Operate real Word locally (SCRINIUM_WORD_TRIAL required)",
    )
    mode.add_argument(
        "--check",
        type=Path,
        metavar="DOCX",
        help="Check a saved Aster/Birch trial only",
    )
    options = args.parse_args(argv)
    if options.check:
        try:
            result = inspect(options.check)
        except ValueError:
            print("Unsupported Word trial document", file=sys.stderr)
            return 2
        print(json.dumps(result))
        return int(result["status"] != "PASS")
    folder = os.environ.get("SCRINIUM_WORD_TRIAL")
    if (
        sys.platform != "win32"
        or os.getenv("GITHUB_ACTIONS")
        or os.getenv("CI")
        or not folder
        or not os.getenv("LOCALAPPDATA")
    ):
        print(
            "Word E2E requires a local Windows session and SCRINIUM_WORD_TRIAL pointing to the registered EXE folder.",
            file=sys.stderr,
        )
        return 2
    root = Path(os.environ["LOCALAPPDATA"]) / "Scrinium" / "WordQA"
    root.mkdir(parents=True, exist_ok=True)
    output = Path(tempfile.mkdtemp(prefix="run-", dir=root))
    print(f"Trial results: {output}", flush=True)
    return report(Path(folder), output)


if __name__ == "__main__":
    sys.exit(main())
