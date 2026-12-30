"""Measure title search through the first painted result in private Xvfb.

Run python3 -B tests/bench_library_screen.py BINARY in the desktop shell.
Only synthetic titles, authors, years and journal names are populated.
Samples include pasting the query, Enter, worker dispatch and screen polling.
Index creation, focus, calibration and clipboard verification are untimed.
"""

import argparse
import json
import mmap
import struct
import sys
from contextlib import closing
from pathlib import Path
from sqlite3 import connect
from statistics import median
from time import perf_counter, sleep

from bench_word_screen import p95
from test_library_e2e import Desktop, output, private_display, running, xdo

# Registration order. The unfiltered first title belongs to neither group.
CASES = {"Elm": "sample000002", "Waterfall": "sample000010"}


def seed(path, count):
    with closing(connect(path.as_uri() + "?mode=rw", uri=True)) as db, db:
        if db.execute("SELECT 1 FROM works LIMIT 1").fetchone():
            raise ValueError("Expected a new, empty library")
        db.execute(
            """
            WITH RECURSIVE ids(i) AS (
              VALUES (1) UNION ALL SELECT i+1 FROM ids WHERE i < ?
            )
            INSERT INTO works(citation_key,kind,title,year,container_title)
            SELECT printf('sample%06d',i), 'report',
              CASE WHEN i=2 THEN 'Elm' WHEN i%10=0 THEN printf('Waterfall Spring %06d',i)
                   ELSE printf('Ordinary title %06d',i) END,
              1990+i%35, printf('Journal %04d',i%1500) FROM ids ORDER BY i
            """,
            (count,),
        )
        db.execute(
            """INSERT INTO authors(work_id,position,family,given_name)
               SELECT id,0,printf('Family %05d',id%10000),'Alex' FROM works"""
        )


def title_reader(pixels, window):
    # Xvfb -fbdir stores a little-endian ZPixmap after its XWD header.
    header = struct.unpack_from(">25I", pixels)
    if header[1:4] != (7, 2, 24) or header[7] != 0 or header[11] != 32:
        raise RuntimeError("Unsupported Xvfb pixel format")
    geometry = dict(
        line.split("=", 1)
        for line in xdo("getwindowgeometry", "--shell", window).splitlines()
    )
    stride = header[12]
    start = header[0] + 12 * header[19]
    start += (int(geometry["Y"]) + 255) * stride + (int(geometry["X"]) + 499) * 4
    # Use the first 132 px of the title field, within the 154 px default
    # column. Exclude separators, the year and the selection indicator.
    offsets = [start + row * stride for row in range(19)]

    def read():
        return b"".join(pixels[row : row + 132 * 4 : 4] for row in offsets)

    return read


def verify_idle(current, target):
    if current == target:
        raise AssertionError("Stale results would satisfy the next search")


def measure(desktop, read, groups, samples):
    def prepare(query):
        desktop.copy(query)
        desktop.key("ctrl+f", "ctrl+a")

    def submit():
        xdo("key", "--delay", "1", "ctrl+v", "Return")

    def verify_key(key):
        def matches():
            desktop.key("ctrl+f", "Down", "ctrl+c")
            return desktop.clipboard() == key

        desktop.wait("first row " + key, matches)

    # Calibrate both renderings on this display. Distinct ink extents prove
    # the correct title is visible, not a spinner or a focus transition.
    desktop.copy("pending")
    verify_key("sample000001")

    def title():
        data = read()
        # The row background changes when selection follows a search. Compare
        # dark ink extents rather than antialiasing or highlight colors.
        if min(data) >= 125:
            return None
        wide = any(min(data[i + 85 : i + 110]) < 125 for i in range(0, len(data), 132))
        return "Waterfall" if wide else "Elm"

    for query, key in CASES.items():
        prepare(query)
        submit()
        desktop.wait(query, lambda query=query: title() == query)
        verify_key(key)

    for group in range(1, groups + 1):
        results = {query: [] for query in CASES}
        for _ in range(samples):
            for query, key in CASES.items():
                prepare(query)
                verify_idle(title(), query)
                start = perf_counter()
                submit()
                while title() != query:
                    if perf_counter() - start > 15 or desktop.app.poll() is not None:
                        raise TimeoutError(f"No matching frame for {query}")
                    sleep(0.002)
                results[query].append(round((perf_counter() - start) * 1000, 1))
                verify_key(key)
        yield {
            "group": group,
            "samples_ms": results,
            "median_ms": {q: median(v) for q, v in results.items()},
            "p95_ms": {q: p95(v) for q, v in results.items()},
        }


def run(args):
    desktop = Desktop(args.binary)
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
        with desktop.start():
            pass  # Initialize using this exact binary's schema.
        seed(desktop.db, args.rows)
        with (
            desktop.start(path=desktop.db),
            (Path.home() / "Xvfb_screen0").open("rb") as raw,
            mmap.mmap(raw.fileno(), 0, access=mmap.ACCESS_READ) as pixels,
        ):
            read = title_reader(pixels, desktop.window())
            desktop.wait("initial results", lambda: min(read()) < 125)
            for report in measure(desktop, read, args.groups, args.samples):
                print(json.dumps({"rows": args.rows, **report}), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--rows", type=int, default=100000)
    parser.add_argument("--groups", type=int, default=3)
    parser.add_argument("--samples", type=int, default=30)
    options = parser.parse_args()
    if options.rows < 10 or options.groups < 1 or options.samples < 1:
        parser.error("Use at least 10 rows and positive group and sample counts")
    sys.exit(
        private_display(
            options.binary,
            lambda: run(options),
            framebuffer=True,
            extra_args=(
                "--rows",
                str(options.rows),
                "--groups",
                str(options.groups),
                "--samples",
                str(options.samples),
            ),
        )
    )
