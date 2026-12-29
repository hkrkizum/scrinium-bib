"""Start the packaged GUI on a private display in a clean Ubuntu container."""

import argparse
import os
import subprocess
import time
from pathlib import Path
from tempfile import TemporaryDirectory

CHOOSER = "\u30e9\u30a4\u30d6\u30e9\u30ea\u3092\u9078\u629e"


def check_dependencies(binary):
    linked = subprocess.check_output(["ldd", binary], timeout=10, text=True)
    print(linked, flush=True)
    if any(name in linked for name in ("libxkbcommon", "libxcb-xkb", "not found")):
        raise AssertionError("Unexpected startup dependency in the Linux release")
    installed = subprocess.check_output(["ldconfig", "-p"], timeout=10, text=True)
    if "libxkbcommon-x11.so.0" in installed:
        raise AssertionError("The runtime image must not provide libxkbcommon-x11")


def wait_for_chooser(app):
    deadline = time.monotonic() + 45
    while time.monotonic() < deadline:
        if app.poll() is not None:
            raise AssertionError(
                f"GUI exited before showing a window: {app.returncode}"
            )
        found = subprocess.run(
            ["xdotool", "search", "--onlyvisible", "--pid", str(app.pid)],
            stdout=subprocess.PIPE,
            timeout=5,
            check=False,
        )
        for window in found.stdout.split():
            title = subprocess.check_output(
                ["xdotool", "getwindowname", window], timeout=5
            )
            if title.decode().strip() == CHOOSER:
                return window
        time.sleep(0.1)
    raise AssertionError("Timed out waiting for the library chooser")


def exercise(binary):
    with TemporaryDirectory() as home:
        env = {
            "HOME": home,
            "PATH": os.environ["PATH"],
            "DISPLAY": os.environ["DISPLAY"],
            "XAUTHORITY": os.environ["XAUTHORITY"],
            "XDG_RUNTIME_DIR": home,
            "XDG_SESSION_TYPE": "x11",
            "LC_ALL": "C.UTF-8",
            "LIBGL_ALWAYS_SOFTWARE": "1",
            "VK_ICD_FILENAMES": os.environ["VK_ICD_FILENAMES"],
        }
        # No arguments: exercise first launch, not a build-time probe.
        with subprocess.Popen([binary], cwd=home, env=env) as app:
            try:
                chooser = wait_for_chooser(app)
                subprocess.run(
                    ["xdotool", "windowfocus", "--sync", chooser, "key", "Escape"],
                    timeout=5,
                    check=True,
                )
                if app.wait(timeout=15) != 0:
                    raise AssertionError("The library chooser did not close cleanly")
            finally:
                if app.poll() is None:
                    app.kill()
    print("Linux release opened the library chooser and exited on Escape")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    executable = parser.parse_args().binary.resolve(strict=True)
    check_dependencies(executable)
    exercise(executable)
