"""Measure the 540 px Word preview in an isolated software-rendered Xvfb.

Run in the desktop shell with the scrinium-bib executable to measure.
When measuring a release build, add --fixture-binary PATH_TO_DEBUG_BUILD
to create the test project with the debug-only draft exercise.
Use --odt to measure Writer and --saves 30 to estimate the save p95.
Use --pages 100 --cycles 32 --idle 60 to measure retention after repeated opens.
The timings are upper bounds that include input and screen capture overhead.
No real library, desktop or clipboard is used. Only JSON records go to stdout.
"""

import argparse
import hashlib
import json
import mmap
import os
import struct
import subprocess
import sys
from contextlib import redirect_stdout
from pathlib import Path
from statistics import median
from time import perf_counter, sleep
from unittest.mock import patch

from bench_word_preview import memory
from performance.metrics import retention
from performance.observation import Lifetime, Session
from test_library_e2e import Desktop, output, private_display, running, xdo
from test_odt_drafts import odt, publish
from test_word_drafts import exercise_drafts, write_draft

SAMPLES = 3


def memory_row(row):
    """Keep the existing direct-child series, with a separate descendant total."""
    app = row["anon_bytes"]

    def with_children(key):
        value = row[key]
        return None if value is None else round((app + value) / 1048576, 1)

    return {
        **row,
        "app_mib": app / 1048576,
        "total_mib": with_children("direct_child_anon_bytes"),
        "tree_mib": with_children("child_tree_anon_bytes"),
    }


def sample(path, count, revised):
    lead = (
        "After save this paragraph should reach well beyond the middle of the page."
        if revised
        else "Original."
    )
    native_odt = path.suffix == ".odt"

    def paragraph(text, *, page_break=False):
        if native_odt:
            style = ' text:style-name="Next"' if page_break else ""
            return f"<text:p{style}>{text}</text:p>"
        props = "<w:pPr><w:pageBreakBefore/></w:pPr>" if page_break else ""
        return f"<w:p>{props}<w:r><w:t>{text}</w:t></w:r></w:p>"

    extra = [paragraph(lead)]
    for page in range(1, count + 1):
        if page > 1:
            extra.append(
                paragraph(
                    f"Page {page} starts with a broad heading for the screen test.",
                    page_break=True,
                )
            )
        for n in range(6):
            extra.append(
                paragraph(
                    f"Paragraph {page}.{n + 1} with text in two scripts. "
                    "&#21407;&#31295;&#12398;&#30906;&#35469;."
                )
            )
    if native_odt:
        path.write_bytes(odt(extra="".join(extra)))
    else:
        write_draft(path, extra="".join(extra))


def p95(samples):
    """Nearest rank. Keep the individual samples in the report as well."""
    return sorted(samples)[(len(samples) * 95 - 1) // 100]


def check_page_count(binary, path, count):
    # Ask for the layout only, outside the timed section.
    data = path.read_bytes()
    atlas = subprocess.run(
        [binary, "--docx-page-worker", "stream"],
        input=struct.pack("<I", len(data)) + data,
        capture_output=True,
        timeout=90,
        check=True,
    ).stdout
    if struct.unpack_from("<I", atlas, 4)[0] != count:
        raise ValueError("The fixture overflowed its intended number of pages")


def screen(pixels, native_odt):
    # Xvfb writes an XWD header followed by a colormap and the visible
    # framebuffer. Read it directly to avoid process startup on every poll.
    header = struct.unpack_from(">25I", pixels)
    if header[1:4] != (7, 2, 24) or header[7] != 0 or header[11] != 32:
        raise RuntimeError("Expected Xvfb with a 24-bit little-endian ZPixmap")
    stride = header[12]
    offset = header[0] + 12 * header[19]
    # The floating preview is placed at 50,60 with a one-pixel dwm border.
    offset += 61 * stride + 51 * 4
    return lambda: frame(pixels, offset, stride, native_odt)


def frame(pixels, offset, stride, native_odt):
    def ink(x, y, width, height):
        for row in range(y, y + height):
            start = offset + row * stride + 4 * x
            if min(pixels[start : start + 4 * width : 4]) < 145:
                return True
        return False

    # Native ODT defaults to no page margins. On page 2 the heading
    # extends well beyond the shorter first line of page 1 in both formats.
    x, first, lead = (10, 52, 103) if native_odt else (71, 112, 199)
    if ink(23, 220 if native_odt else 145, 40, 26):
        return "actual-size"
    if ink(x + 190, first, 55, 11):
        return "next-page"
    if ink(x, first, 60, 11) and ink(x, lead, 35, 11):
        return "revised" if ink(x + 160, lead, 80, 11) else "original"
    return None


def measure(desktop, path, count, read, save_count, monitor):
    def until(target, action, app_samples=None):
        start = perf_counter()
        action()
        next_sample = start + 0.05
        while perf_counter() - start < 120:
            if desktop.app.poll() is not None:
                raise RuntimeError("Preview exited")
            if read() == target:
                return round((perf_counter() - start) * 1000, 1)
            if app_samples is not None and perf_counter() >= next_sample:
                # Scanning /proc for all children can take longer than the
                # entire reload. Sample the main process alone on this path.
                value = memory(desktop.app.pid)["worker_anon_mib"]
                if value is not None:
                    app_samples.append(value)
                next_sample += 0.05
            sleep(0.005)
        raise TimeoutError(f"Never saw the {target} text")

    def key(name):
        # Avoid the deliberate inter-key delays from the UI smoke tests.
        xdo("key", "--delay", "1", name)

    desktop.wait("fit manuscript width", lambda: read() == "original")
    sleep(1)
    idle = memory_row(monitor.sample())["total_mib"]
    capture = []
    saves = []
    during = []
    turns = []
    zooms = []
    state = "original"
    saved = path.with_name("pending" + path.suffix)
    for i in range(save_count):
        start = perf_counter()
        if read() != state:
            raise AssertionError("The baseline frame changed unexpectedly")
        capture.append(round((perf_counter() - start) * 1000, 1))
        revised = i % 2 == 0
        sample(saved, count, revised)
        expected_digest = hashlib.sha256(saved.read_bytes()).digest()
        state = "revised" if revised else "original"
        saves.append(until(state, lambda: saved.replace(path), during))
        if hashlib.sha256(path.read_bytes()).digest() != expected_digest:
            raise AssertionError("preview changed a revision")
    updated = memory_row(monitor.sample())["total_mib"]

    # Warm both adjacent pages before measuring a keyboard turn.
    until("next-page", lambda: key("Page_Down"))
    until(state, lambda: key("Page_Up"))
    sleep(1)
    after = memory_row(monitor.sample())["total_mib"]
    for _ in range(SAMPLES):
        turns.append(until("next-page", lambda: key("Page_Down")))
        until(state, lambda: key("Page_Up"))
        zooms.append(until("actual-size", lambda: key("ctrl+0")))
        until(state, lambda: desktop.click(465, 682))

    timings = {
        "capture": capture,
        "save_to_visible": saves,
        "warm_page_down": turns,
        "zoom_to_100": zooms,
    }
    return {
        "format": path.suffix[1:],
        "pages": count,
        "idle_anon_mib": idle,
        "saving_app_anon_mib": max(during, default=None),
        "updated_anon_mib": updated,
        "width_px": 540,
        "preview_anon_mib": after,
        "samples_ms": timings,
        "median_ms": {k: median(v) for k, v in timings.items()},
        "p95_ms": {k: p95(v) for k, v in timings.items()},
    }


def open_preview(desktop, library):
    desktop.open_manuscript_preview(library)
    sleep(0.5)
    preview = desktop.window()
    xdo("mousemove", "--window", preview, "140", "200")
    desktop.key("alt+shift+space")
    xdo("windowsize", preview, "540", "730")
    xdo("windowmove", preview, "50", "60")
    xdo("mousemove", "--window", preview, "21", "509")


def exercise(desktop, path, count, save_count, cycles, idle, allocator_control):
    root = path.parent
    sample(path, count, False)
    check_page_count(desktop.binary, path, count)
    trace = root / f"trace-{count}.txt"
    env = {
        "SCRINIUM_CONFIG_DIR": str(root / "config"),
        "SCRINIUM_PERF_TRACE": str(trace),
    }
    if allocator_control:
        env["GLIBC_TUNABLES"] = (
            "glibc.malloc.arena_max=2:glibc.malloc.trim_threshold=131072:"
            "glibc.malloc.mmap_threshold=131072"
        )
    with (
        patch.dict(os.environ, env),
        desktop.start(path=root / "library.sqlite3"),
    ):
        library = desktop.window()
        monitor = Session(desktop.app)
        first = monitor.sample()
        sleep(0.5)
        steady = memory_row(monitor.sample())
        before = steady["total_mib"]
        baseline = Lifetime.read(trace) if trace.exists() else Lifetime()
        observations = []
        immediate = []
        late = missing = 0

        def close(expected):
            nonlocal late, missing
            monitor.sample()
            desktop.key("Escape")
            desktop.wait("closed", lambda: desktop.window() == library)
            closed = perf_counter()
            immediate.append(monitor.sample())
            sleep(max(0, closed + 1 - perf_counter()))
            row = memory_row(monitor.sample())
            observations.append(row)
            if hashlib.sha256(path.read_bytes()).digest() != expected:
                raise AssertionError("preview changed the source")
            while True:
                delta = (
                    Lifetime.read(trace).live - baseline.live if trace.exists() else 0
                )
                if (
                    not row["descendants"] and not delta
                ) or perf_counter() >= closed + 5:
                    break
                sleep(0.1)
                row = monitor.sample()
            late = max(late, row["descendants"])
            missing = max(missing, abs(delta))

        expected = hashlib.sha256(path.read_bytes()).digest()
        open_preview(desktop, library)
        with (
            (Path.home() / "Xvfb_screen0").open("rb") as raw,
            mmap.mmap(raw.fileno(), 0, access=mmap.ACCESS_READ) as pixels,
        ):
            result = measure(
                desktop,
                path,
                count,
                screen(pixels, path.suffix == ".odt"),
                save_count,
                monitor,
            )
        after = result["preview_anon_mib"]
        result["allocator_control"] = env.get("GLIBC_TUNABLES")
        result["library_anon_mib"] = before
        result["anon_delta_mib"] = (
            round(after - before, 1) if None not in (before, after) else None
        )
        close(hashlib.sha256(path.read_bytes()).digest() if save_count else expected)
        result["closed_anon_mib"] = observations[0]["total_mib"]
        for _ in range(1, cycles):
            sample(path, count, False)
            expected = hashlib.sha256(path.read_bytes()).digest()
            open_preview(desktop, library)
            with (
                (Path.home() / "Xvfb_screen0").open("rb") as raw,
                mmap.mmap(raw.fileno(), 0, access=mmap.ACCESS_READ) as pixels,
            ):
                read = screen(pixels, path.suffix == ".odt")
                desktop.wait(
                    "reopened document", lambda read=read: read() == "original"
                )
            sleep(1)
            close(expected)
        result["after_each_close_mib"] = [o["total_mib"] for o in observations]
        result["app_after_each_close_mib"] = [o["app_mib"] for o in observations]
        result["children_after_each_close"] = [o["children"] for o in observations]
        result["retention"] = retention(
            result["app_after_each_close_mib"], result["children_after_each_close"]
        )
        sleep(idle - 1)
        result["idle_after_close_s"] = idle
        end = memory_row(monitor.sample())
        result.update(
            first=first,
            steady=steady,
            immediate=immediate,
            after_each_close=observations,
            after_idle=end,
        )
        result["after_last_idle_mib"] = end["total_mib"]
        result["after_last_idle_app_mib"] = end["app_mib"]
        result["after_last_idle_children"] = end["children"]
        events = Lifetime.read(trace) if trace.exists() else Lifetime()
        opened = events.attached - baseline.attached
        result["resources"] = {
            "subscriptions": opened,
            "remaining_subscriptions": max(missing, abs(events.live - baseline.live))
            if opened >= cycles
            else None,
            "owned_workers_after_deadline": max(late, end["descendants"]),
        }
    return result


def run(
    binary,
    fixture_binary,
    native_odt,
    save_count,
    pages,
    cycles,
    idle,
    allocator_control,
):
    desktop = Desktop(binary)
    root = Path.home() / "bench"
    with redirect_stdout(sys.stderr):
        if native_odt:
            root.mkdir()
            path = root / "original.odt"
            path.write_bytes(odt())
            publish(fixture_binary, path)
        else:
            path = root / "original.docx"
            exercise_drafts(fixture_binary, root)
    if b"window id" in output("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"):
        raise RuntimeError("Refusing to use an existing window manager")
    with running("dwm"):
        desktop.wait(
            "window manager",
            lambda: (
                b"window id" in output("xprop", "-root", "_NET_SUPPORTING_WM_CHECK")
            ),
        )
        desktop.key("alt+m")
        for count in [pages] if pages else (10, 100):
            print(
                json.dumps(
                    exercise(
                        desktop,
                        path,
                        count,
                        save_count,
                        cycles,
                        idle,
                        allocator_control,
                    )
                ),
                flush=True,
            )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument(
        "--fixture-binary",
        type=Path,
        help="Debug executable for project setup only (defaults to binary)",
    )
    parser.add_argument("--saves", type=int, default=SAMPLES)
    parser.add_argument("--odt", action="store_true")
    parser.add_argument(
        "--allocator-control",
        action="store_true",
        help="Compare with restricted glibc arenas and fixed trim and mmap thresholds",
    )
    parser.add_argument("--pages", type=int, choices=(10, 100))
    parser.add_argument("--cycles", type=int, default=1)
    parser.add_argument("--idle", type=int, default=1)
    args = parser.parse_args()
    if args.cycles < 1 or args.idle < 1:
        parser.error("--cycles and --idle must be positive")
    if args.saves <= 0:
        parser.error("--saves must be positive")
    fixture = (args.fixture_binary or args.binary).resolve(strict=True)
    sys.exit(
        private_display(
            args.binary,
            lambda: run(
                args.binary,
                fixture,
                args.odt,
                args.saves,
                args.pages,
                args.cycles,
                args.idle,
                args.allocator_control,
            ),
            framebuffer=True,
            extra_args=(
                "--fixture-binary",
                fixture,
                "--saves",
                str(args.saves),
                "--cycles",
                str(args.cycles),
                "--idle",
                str(args.idle),
                *(["--pages", str(args.pages)] if args.pages else []),
                *(["--odt"] if args.odt else []),
                *(["--allocator-control"] if args.allocator_control else []),
            ),
        )
    )
