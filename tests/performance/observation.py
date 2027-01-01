"""Counters scoped to one test-owned application. No process names or document data."""

import os
from dataclasses import dataclass
from pathlib import Path
from threading import Lock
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
    # Exiting tasks can lose their address space before the parent waits.
    # A missing RSS must not turn that child into evidence of a clean shutdown.
    after = (proc / "stat").read_text().rsplit(")", 1)[1].split()
    if fields[19] != after[19]:
        raise ProcessLookupError("PID changed while sampling")
    return {
        "pid": pid,
        "state": after[0],
        "birth": int(fields[19]),
        "anon_bytes": memory.get("RssAnon"),
        "rss_bytes": memory.get("VmRSS"),
        "fd": None if after[0] == "Z" else len(list((proc / "fd").iterdir())),
        "threads": int(fields[17]),
        "cpu_seconds": (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK"),
    }


def parent_map(cache):
    # Some kernels omit task/*/children. Read parent IDs once per sample.
    # Avoid rereading unrelated old zombies on long-running hosts. Never
    # cache a live process, nor identify a process by PID alone.
    if Path("/proc/self/task", str(os.getpid()), "children").is_file():
        return None
    result = {}
    pending = {}
    with os.scandir("/proc") as entries:
        for entry in entries:
            if not entry.name.isdigit():
                continue
            key = (entry.name, entry.inode())
            parent = cache.get(key)
            if parent is None:
                try:
                    with open(entry.path + "/stat", "rb") as source:
                        fields = source.read().rsplit(b")", 1)[1].split()
                except (FileNotFoundError, ProcessLookupError, PermissionError):
                    continue
                parent = int(fields[1])
                if fields[0] == b"Z":
                    pending[key] = parent
            else:
                pending[key] = parent
            result.setdefault(parent, set()).add(int(entry.name))
    cache.clear()
    cache.update(pending)
    return result


def children(pid, fallback):
    if fallback is not None:
        return fallback.get(pid, ())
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
        self.zombies = {}
        self._lock = Lock()
        self.peak_rss = self.peak_anon = 0

    def sample(self):
        with self._lock:
            return self._snapshot()

    def _snapshot(self):
        pid = self.app.pid
        if self.app.poll() is not None:
            raise AssertionError("unexpected application exit")
        data = counters(pid)
        if self.birth != data["birth"]:
            raise AssertionError("session restarted")
        if data["rss_bytes"] is None or data["anon_bytes"] is None:
            raise ValueError("application memory unavailable")
        self.peak_rss = max(self.peak_rss, data["rss_bytes"])
        self.peak_anon = max(self.peak_anon, data["anon_bytes"])
        live = {}
        fallback = parent_map(self.zombies)
        direct = children(pid, fallback)
        # Include children still alive after their parent exited. A recycled
        # pid never inherits its former owner's lifetime.
        pending = [(p, None) for p in direct] + list(self.seen)
        while pending:
            child, birth = pending.pop()
            try:
                row = counters(child)
            except (ProcessLookupError, FileNotFoundError):
                continue
            key = (child, row["birth"])
            if key in live or (birth is not None and key[1] != birth):
                continue
            live[key] = row
            pending.extend((p, None) for p in children(child, fallback))
        self.seen = set(live)
        immediate = [row for (child, _), row in live.items() if child in direct]

        def total(rows, field):
            values = [r[field] for r in rows]
            return None if None in values else sum(values)

        return {
            **data,
            "elapsed_seconds": round(monotonic() - self.start, 3),
            "children": len(immediate),
            "descendants": len(live),
            "unreaped_children": sum(row["state"] == "Z" for row in live.values()),
            "peak_sampled_rss_bytes": self.peak_rss,
            "peak_sampled_anon_bytes": self.peak_anon,
            "direct_child_rss_bytes": total(immediate, "rss_bytes"),
            "direct_child_anon_bytes": total(immediate, "anon_bytes"),
            "child_tree_rss_bytes": total(live.values(), "rss_bytes"),
            "child_tree_anon_bytes": total(live.values(), "anon_bytes"),
        }
