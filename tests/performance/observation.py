"""Counters scoped to one test-owned application. No process names or document data."""

import os
from dataclasses import dataclass
from pathlib import Path
from time import monotonic


def phase(seconds):
    if seconds < 900:
        return "initial"
    return "exercise" if seconds < 6300 else "final"


@dataclass
class Lifetime:
    live: int = 0
    requests: int = 0
    exports: int = 0
    attached: int = 0

    def add(self, event):
        if event == "+subscription":
            self.live += 1
            self.attached += 1
        elif event == "-subscription":
            self.live -= 1
            if self.live < 0:
                raise AssertionError("duplicate release")
        elif event == "request":
            self.requests += 1
        elif event == "exports":
            self.exports += 1
        else:
            raise ValueError("unknown event")

    @classmethod
    def read(cls, path):
        result = cls()
        for event in path.read_text().splitlines():
            result.add(event)
        return result


def counters(pid):
    proc = Path("/proc") / str(pid)
    fields = (proc / "stat").read_text().rsplit(")", 1)[1].split()
    memory = {}
    for line in (proc / "status").read_text().splitlines():
        key, _, value = line.partition(":")
        if key in ("RssAnon", "VmRSS"):
            memory[key] = int(value.split()[0]) * 1024
    return {
        "pid": pid,
        "birth": int(fields[19]),
        "anon_bytes": memory["RssAnon"],
        "rss_bytes": memory["VmRSS"],
        "fd": len(list((proc / "fd").iterdir())),
        "threads": int(fields[17]),
        "cpu_seconds": (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK"),
    }


def children(pid):
    result = set()
    for p in (Path("/proc") / str(pid) / "task").glob("*/children"):
        try:
            result.update(map(int, p.read_text().split()))
        except (ProcessLookupError, FileNotFoundError):
            pass
    return result


class Session:
    def __init__(self, app):
        self.app = app
        self.birth = counters(app.pid)["birth"]
        self.start = monotonic()
        self.seen = set()

    def sample(self):
        pid = self.app.pid
        if self.app.poll() is not None:
            raise AssertionError("unexpected application exit")
        data = counters(pid)
        if self.birth != data["birth"]:
            raise AssertionError("session restarted")
        live = set()
        direct = children(pid)
        # Include children still alive after their parent exited. A recycled
        # pid never inherits its former owner's lifetime.
        pending = [(p, None) for p in direct] + list(self.seen)
        child_rss = child_anon = 0
        while pending:
            child, birth = pending.pop()
            try:
                row = counters(child)
            except (ProcessLookupError, FileNotFoundError, KeyError):
                continue
            key = (child, row["birth"])
            if key in live or (birth is not None and key[1] != birth):
                continue
            live.add(key)
            child_rss += row["rss_bytes"]
            child_anon += row["anon_bytes"]
            pending.extend((p, None) for p in children(child))
        self.seen = live
        return {
            **data,
            "elapsed_seconds": round(monotonic() - self.start, 3),
            "children": len(direct),
            "descendants": len(live),
            "child_tree_rss_bytes": child_rss,
            "child_tree_anon_bytes": child_anon,
        }
