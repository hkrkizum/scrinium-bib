"""Run in a temporary workspace with DUCKDB_LIB_DIR and loader path configured."""

import os
import subprocess
import sys
import tempfile
from pathlib import Path

MANIFEST = """
[workspace]
[package]
name = "research-db"
version = "0.0.0"
edition = "2024"
publish = false
[dependencies]
duckdb = { default-features = false, version = "=1.20001.0" }
rusqlite = { version = "=0.44.0", features = ["functions", "bundled"] }
[dev-dependencies]
tempfile = { version = "=3.27.0", default-features = false }
[profile.release]
opt-level = 2
strip = true
"""


def main():
    if not os.environ.get("DUCKDB_LIB_DIR"):
        raise SystemExit("Set DUCKDB_LIB_DIR to the directory of libduckdb.so")
    with tempfile.TemporaryDirectory(prefix="research-db-") as tmp:
        work = Path(tmp)
        (work / "src").mkdir()
        (work / "Cargo.toml").write_text(MANIFEST)
        (work / "src/main.rs").write_bytes(
            Path(__file__).with_name("probe.rs.in").read_bytes()
        )
        target = Path(os.getenv("CARGO_TARGET_DIR", work / "build")).resolve()
        for task in ["test", "build"]:
            subprocess.run(
                ["cargo", task, "--release", "--all-targets", "--target-dir", target],
                cwd=work,
                stdout=sys.stderr,
                check=True,
            )
        probe = target / "release/research-db"
        print(
            "pass,engine,n,case,first_ms,p50_ms,p95_ms,bytes,rss_kib,hwm_kib,returned",
            flush=True,
        )
        engines = ["sqlite", "duckdb", "both"]
        for iteration in range(3):
            for size in [100, 200, 1000, 10000]:
                for engine in engines:
                    with tempfile.TemporaryDirectory(dir=work) as case:
                        for action in ["load", "read"]:
                            rows = subprocess.check_output(
                                [probe, action, case, engine, str(size)], text=True
                            )
                            for row in rows.splitlines():
                                print(f"{iteration + 1},{row}", flush=True)
            engines.append(engines.pop(0))


if __name__ == "__main__":
    main()
