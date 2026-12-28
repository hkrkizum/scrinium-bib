"""Run a real Writer round trip from the Rust-generated acceptance fixture."""

import json
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

from host import launch
from journey import exercise
from odt import inspect


def main():
    if sys.platform != "linux" or len(sys.argv) != 2:
        raise SystemExit("Run mise run writer:e2e on Linux")
    fixtures = Path(__file__).parent.parent / "fixtures" / "references.json"
    titles = [item["title"] for item in json.loads(fixtures.read_text("utf-8"))[:2]]
    plans = json.loads(subprocess.check_output([sys.argv[1]], timeout=30))
    with TemporaryDirectory(prefix="scrinium-writer-") as directory:
        path = Path(directory).resolve() / "fixture.odt"
        exercise(plans, titles, path, launch, inspect)
    print("PASS Writer shutdown and cleanup")


if __name__ == "__main__":
    main()
