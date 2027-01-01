"""Exercise real UI and process lifetimes on a private software-rendered desktop."""

import argparse
import hashlib
import json
import mmap
import os
import sqlite3
import struct
import sys
from collections import defaultdict
from contextlib import closing
from pathlib import Path
from threading import Event, Thread
from time import monotonic, sleep

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from bench_library_screen import seed
from performance.observation import Lifetime, Session, phase
from test_extraction_e2e import study
from test_library_e2e import Desktop, citation_id, output, private_display, running

EDIT_CASES = {
    "M02": "edit_and_import",
    "M02-editor": "edit_authors",
    "M02-import": "import_preview",
}


def fixture(d):
    with d.start():
        # dwm publishes its X11 identity before it has finished grabbing
        # shortcuts. Confirm monocle layout with a mapped client, otherwise
        # the second window can open tiled at 879 px instead of 1600 px.
        d.key("alt+m")
        creation = Session(d.app).sample()
    seed(d.db, 1)
    data = study()
    path = d.db.parent / "study.pdf"
    path.write_bytes(data)
    (d.db.parent / "trial.nbib").write_text(
        "PMID- 10001\nTI  - Synthetic research article.\nDP  - 2024\nFAU - Sample, Taylor\n"
    )
    # Exercise the real startup refresh on a registered empty CSL JSON.
    # A schema change must fail setup rather than silently lose coverage.
    with closing(sqlite3.connect(d.db)) as db, db:
        d.key_id = citation_id(
            db.execute("SELECT token FROM citation_ids WHERE work_id=1").fetchone()[0]
        )
        db.execute(
            "INSERT INTO attachments(work_id,role,mode,name,path,sha256) SELECT id,'main','external','study.pdf',?,? FROM works",
            (str(path), hashlib.sha256(data).hexdigest()),
        )
        db.execute("""CREATE TABLE scrinium_export_instance (
    slot INTEGER PRIMARY KEY CHECK(slot = 1),
    token BLOB NOT NULL CHECK(length(token) = 16)
) STRICT""")
        db.execute("INSERT INTO scrinium_export_instance VALUES (1, zeroblob(16))")
    book = d.db.parent / "references.json"
    book.write_text("[]")
    registry = d.config.parent / "exports"
    registry.mkdir(parents=True, exist_ok=True)
    key = hashlib.sha256(os.fsencode(d.db.resolve())).hexdigest()
    (registry / (key + ".json")).write_text(
        json.dumps(
            [
                {
                    "instance": "0" * 32,
                    "path": str(book),
                    "source": {"Fixed": [1]},
                    "format": "csl_json",
                    "digest": hashlib.sha256(book.read_bytes()).hexdigest(),
                    "keys": [],
                }
            ]
        )
    )
    return book, creation


class Screen(Desktop):
    tracker = None

    def wait(self, description, condition):
        super().wait(description, condition)
        if self.tracker is not None:
            self.tracker.sample()

    def attach(self):
        with (Path.home() / "Xvfb_screen0").open("rb") as source:
            self.image = mmap.mmap(source.fileno(), 0, access=mmap.ACCESS_READ)
        header = struct.unpack_from(">25I", self.image)
        if header[1:4] != (7, 2, 24) or header[7] != 0 or header[11] != 32:
            raise RuntimeError("unsupported Xvfb layout")
        self.stride = header[12]
        # dwm has a 20 pixel title bar and a 1 pixel left border.
        self.offset = header[0] + 12 * header[19] + 20 * self.stride + 4

    def pixels(self, x, y, w, h):
        if not hasattr(self, "image"):
            return super().pixels(x, y, w, h)
        stride = self.stride
        first = self.offset + y * stride + 4 * x
        buf = b"".join(
            self.image[k : k + 4 * w] for k in range(first, first + stride * h, stride)
        )
        result = bytearray(w * h * 3)
        result[::3] = buf[2::4]
        result[1::3] = buf[1::4]
        result[2::3] = buf[::4]
        return bytes(result)

    def ink(self, x, y, w=60, h=14):
        return len(set(self.pixels(x, y, w, h))) > 16

    def pinned(self):
        return max(self.pixels(90, 96, 38, 1)[::3]) < 16

    def modal(self):
        return min(self.pixels(414, 282, 3, 3)) < 20

    def home(self):
        return (
            self.window() == self.main
            and not self.pinned()
            and not self.modal()
            and self.toolbar_background() == self.original
        )

    def settings(self, pin):
        self.open_settings()
        self.wait("settings", self.modal)
        if pin:
            self.click(597, 665)
            self.wait("settings tab", self.pinned)
        self.key("Escape")
        self.wait("settings closed", self.home)

    def research(self):
        def split():
            line = self.pixels(799, 64, 2, 802)
            return (
                line[:3] in (b"\xdc\xe3\xe8", b"\x00\x46\x8b")
                and line == line[:3] * 1604
            )

        self.click(118, 405)
        self.wait("research window", lambda: self.window() != self.main)
        self.wait("loaded project menu", lambda: min(self.pixels(72, 58, 48, 12)) < 100)
        self.click(100, 28)
        self.wait("folded project menu", lambda: min(self.pixels(72, 58, 48, 12)) > 170)
        self.click(1544, 875)
        self.wait("research tab", lambda: self.window() == self.main and self.pinned())
        self.click(1405, 81)
        self.wait("split", split)
        self.click(1501, 81)
        self.wait("joined", lambda: not split() and self.pinned())
        self.click(100, 126)
        self.wait("retained fold", lambda: min(self.pixels(72, 156, 48, 12)) < 100)
        self.key("Escape")
        self.wait("research closed", self.home)

    def pdf(self):
        self.right_click(518, 264)
        self.wait("PDF item", lambda: self.ink(529, 454, 80, 18))
        self.click(560, 464)
        self.wait("PDF opened", lambda: self.window() != self.main)
        self.wait(
            "PDF loaded",
            lambda: self.ink(336, 65, 90, 18) and self.ink(114, 17, 34, 18),
        )
        self.wait("rendered page", lambda: self.ink(380, 294, 221, 44))
        self.click(86, 23)
        self.key("ctrl+a", "1", "Return")
        self.wait(
            "first page",
            lambda: (
                self.ink(380, 294, 221, 44)
                and self.pixels(332, 312, 1, 1)[1] > 235
                and self.pixels(169, 349, 1, 1)[0] < 244
            ),
        )
        self.click(895, 24)
        self.wait("zoom", lambda: self.ink(276, 345, 202, 56))
        before = self.pixels(52, 16, 16, 18)
        self.click(167, 24)
        self.wait(
            "second page",
            lambda: (
                self.pixels(52, 16, 16, 18) != before and self.ink(276, 345, 202, 56)
            ),
        )
        self.click(115, 75)
        self.type("120")
        self.key("Return")
        self.wait(
            "fifth page and match",
            lambda: (
                self.pixels(80, 357, 1, 1) == bytes([255, 0, 255])
                and self.ink(346, 347, 78, 45)
            ),
        )
        self.copy("pending")
        self.click(1406, 167)
        self.key("ctrl+a", "ctrl+c")
        self.wait(
            "selectable text",
            lambda: (
                "Enrolled 120 participants today."
                in self.clipboard().replace("\n", " ")
            ),
        )
        self.click(72, 23)
        self.key("ctrl+a", "1", "Return")
        self.wait(
            "reset page",
            lambda: self.pixels(80, 357, 1, 1)[1] > 230 and self.ink(155, 342, 197, 59),
        )
        self.key("Escape")
        self.wait("reader closed", self.home)

    def search(self):
        # With one row, an old frame and the filtered list look identical.
        # Observe a no-hit transition first and leave the verified row in
        # place. Clearing the query here could close the next context menu.
        self.key("ctrl+f", "ctrl+a")
        self.type("nomatchfixture")
        self.key("Return")
        self.wait("empty result", lambda: not self.ink(518, 254, 104, 20))
        self.key("ctrl+f", "ctrl+a")
        self.type("Ordinary")
        self.key("Return")
        self.wait("returned to rows", lambda: self.ink(518, 254, 104, 20))
        self.copy("pending")

        def copied():
            self.key("ctrl+f", "Down", "ctrl+c")
            return self.clipboard() == self.key_id

        self.wait("selected search hit", copied)

    def edit(self, case):
        # Keep the original sequence for the public measurement. Each local
        # diagnostic skips one half and is run in a separate process.
        if case not in EDIT_CASES:
            raise ValueError("unknown edit diagnostic")
        if case != "M02-import":
            self.edit_authors()
        if case != "M02-editor":
            self.import_preview()

    def edit_authors(self):
        self.right_click(518, 264)
        self.wait("edit item", lambda: self.ink(529, 302, 52, 18))
        self.click(550, 306)
        self.wait("editor", lambda: self.ink(1230, 782, 154, 20))
        self.wait("author", lambda: self.pixels(1240, 630, 1, 1)[0] < 45)
        self.click(1390, 578)
        self.wait("collapsed authors", lambda: self.pixels(1240, 630, 1, 1)[0] > 180)
        self.click(1390, 578)
        self.wait("expanded authors", lambda: self.pixels(1240, 630, 1, 1)[0] < 45)
        self.click(1536, 794)
        self.wait("returned to detail", lambda: self.ink(1230, 280, 154, 22))

    def import_preview(self):
        self.click(342, 29)
        self.wait(
            "import", lambda: self.window() != self.main and self.ink(27, 346, 94, 20)
        )
        self.click(273, 148)
        self.copy(str(self.db.parent / "trial.nbib"))
        self.key("ctrl+v")
        self.click(66, 356)
        self.wait(
            "one preview row and detail",
            lambda: (
                self.ink(130, 185, 205, 22)
                and self.ink(809, 300, 63, 22)
                and self.pixels(1400, 816, 1, 1)[0] < 45
            ),
        )
        self.click(1537, 824)
        self.wait("import closed", self.home)


def state(d, book):
    with closing(sqlite3.connect(d.db.as_uri() + "?mode=ro", uri=True)) as db:
        if (
            db.execute("PRAGMA quick_check").fetchone() != ("ok",)
            or db.execute("PRAGMA foreign_key_check").fetchone()
        ):
            raise AssertionError("inconsistent library")
        content = hashlib.sha256()
        for table in ("works", "authors", "attachments"):
            for row in db.execute(f"SELECT * FROM {table} ORDER BY 1"):
                content.update(repr(row).encode())
    paths = [book, *d.config.parent.rglob("*.toml"), *d.config.parent.rglob("*.json")]
    return content.digest(), {p: (p.stat().st_mtime_ns, p.read_bytes()) for p in paths}


def soak(d, monitor):
    # Keep clock observations independent of a slow UI operation. Do not
    # retain any GPUI entity, document data or screenshots.
    trace = []
    stop = Event()
    done = 0

    def sample():
        for n in range(721):
            if stop.wait(max(0, monitor.start + 10 * n - monotonic())):
                return
            row = monitor.sample()
            trace.append(
                {**row, "operations": done, "phase": phase(row["elapsed_seconds"])}
            )

    sampler = Thread(target=sample, daemon=True)
    sampler.start()
    try:
        for cycle in range(18):
            start = monitor.start + 900 + cycle * 300
            sleep(max(0, start - monotonic()))
            while monotonic() < start + 250:
                d.search()
                d.pdf()
                d.research()
                if not d.home() or monotonic() > start + 300:
                    raise AssertionError("operation timeout")
                done += 1
                sleep(5)
        sampler.join()
        if len(trace) != 721:
            raise ValueError("incomplete observations")
        return done, trace
    finally:
        stop.set()
        sampler.join()


def measure(d, args, trace, book, creation):
    d.main = d.window()
    monitor = Session(d.app)
    first = monitor.sample()
    d.tracker = monitor
    d.wait("first row", lambda: d.ink(518, 254, 104, 20))
    d.wait(
        "tracked publication",
        lambda: book.read_text() != "[]" and bool(json.loads(book.read_text())),
    )
    sleep(1)
    d.original = d.toolbar_background()
    d.wait("ready", d.home)
    before = state(d, book)
    baseline = Lifetime.read(trace)
    steady = monitor.sample()
    if not baseline.exports:
        raise ValueError("missing startup trace")
    samples = defaultdict(list)
    observations = []
    working = []
    residual_workers = residual_subscriptions = 0
    operations = 0
    result = {"creation": creation, "first": first, "steady": steady}
    if args.case == "T01":
        monitor.start = monotonic()
        operations, result["soak_samples"] = soak(d, monitor)
    else:
        for i in range(args.cycles):
            start = monotonic()
            if args.control:
                name = "idle"
            elif args.case == "L01":
                name = "settings_tab" if i % 2 else "settings_popup"
                d.settings(i % 2)
            elif args.case == "L02":
                name = "split"
                d.research()
            elif args.case == "L03":
                name = "read_pdf"
                d.pdf()
            else:
                name = EDIT_CASES[args.case]
                d.edit(args.case)
            samples[name].append((monotonic() - start) * 1000)
            closed = monotonic()
            working.append(monitor.sample())
            sleep(max(0, closed + 1 - monotonic()))
            snapshot = monitor.sample()
            observations.append(snapshot)
            # Each operation has its own grace period. A later successful
            # close or the long final idle must not hide a missed deadline.
            while True:
                delta = Lifetime.read(trace).live - baseline.live
                if (
                    not snapshot["descendants"] and not delta
                ) or monotonic() >= closed + 5:
                    break
                sleep(0.1)
                snapshot = monitor.sample()
            residual_workers = max(residual_workers, snapshot["descendants"])
            residual_subscriptions = max(residual_subscriptions, abs(delta))
            operations += 1
        sleep(args.idle)
    now = monitor.sample()
    end = Lifetime.read(trace)
    deadline = monotonic() + 5
    while (now["descendants"] or end.live != baseline.live) and monotonic() < deadline:
        sleep(0.1)
        now = monitor.sample()
        end = Lifetime.read(trace)
    attached = end.attached - baseline.attached
    requests = end.requests - baseline.requests
    exports = end.exports - baseline.exports
    if args.case in ("L02", "L03") and not args.control and attached != operations:
        raise AssertionError("missed or duplicate subscription")
    if args.case == "L01" and (requests or exports):
        raise AssertionError("unchanged settings caused refresh")
    result.update(
        cycles_completed=operations,
        samples_ms=samples,
        duration_seconds=now["elapsed_seconds"],
        correct=state(d, book) == before,
        resources={
            "remaining_subscriptions": max(
                residual_subscriptions, abs(end.live - baseline.live)
            ),
            "subscriptions": attached,
            "owned_workers_after_deadline": max(residual_workers, now["descendants"]),
            "requests": requests,
            "exports": exports,
        },
        app_after_each_close_mib=[x["anon_bytes"] / 1048576 for x in observations],
        children_after_each_close=[x["descendants"] for x in observations],
        after_each_close=observations,
        immediate=working,
        after_idle=now,
    )
    return result


def run():
    os.environ.update(LP_NUM_THREADS="2", MAGICK_THREAD_LIMIT="1")
    d = Screen(args.binary)
    with running("dwm"):
        d.wait(
            "wm",
            lambda: (
                b"window id" in output("xprop", "-root", "_NET_SUPPORTING_WM_CHECK")
            ),
        )
        d.key("alt+m")
        book, creation = fixture(d)
        d.attach()
        if args.case in EDIT_CASES:
            with d.start(path=d.db):
                # Direct SQL seeding invalidates the index. The read-only import
                # preview must reject stale rows, so refresh via the real UI first.
                d.search()
                with closing(
                    sqlite3.connect(d.db.as_uri() + "?mode=ro", uri=True)
                ) as db:
                    if db.execute("SELECT count(*) FROM search_dirty").fetchone() != (
                        0,
                    ):
                        raise RuntimeError("fixture search index is not ready")
        trace = Path.home() / "trace"
        os.environ["SCRINIUM_PERF_TRACE"] = str(trace)
        with d.start(path=d.db):
            report = measure(d, args, trace, book, creation)
        d.image.close()
    print(json.dumps(report, allow_nan=False))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("case", choices=["L01", "L02", "L03", *EDIT_CASES, "T01"])
    parser.add_argument("--cycles", type=int, default=4)
    parser.add_argument("--idle", type=int, default=1)
    parser.add_argument("--control", action="store_true")
    args = parser.parse_args()
    sys.exit(
        private_display(args.binary, run, framebuffer=True, extra_args=sys.argv[2:])
    )
