"""Exercise the native library window on a private X server. Run via library:e2e."""

import argparse
import base64
import os
import sqlite3
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing, contextmanager, nullcontext
from pathlib import Path
from tempfile import TemporaryDirectory, mkdtemp


def citation_id(token):
    """Compute the public ID independently of the app's copy and export paths."""
    if not isinstance(token, bytes) or len(token) != 16:
        raise AssertionError("Missing or malformed persistent citation identity")
    return "r" + base64.b32encode(token).decode("ascii").lower().rstrip("=")


def register(desktop, title, key):
    # Wait for the primary button and then the active preview tab after saving.
    desktop.wait(
        "registration button", lambda: min(desktop.pixels(1208, 786, 40, 8)) < 100
    )
    desktop.click(1270, 261)
    desktop.type(title)
    desktop.click(1270, 327)
    desktop.type(key)
    desktop.click(1294, 793)

    with closing(sqlite3.connect(desktop.db.as_uri() + "?mode=ro", uri=True)) as db:
        sql = (
            "SELECT w.citation_key, c.token FROM works w "
            "LEFT JOIN citation_ids c ON c.work_id = w.id WHERE w.title = ?"
        )

        desktop.wait(
            f"saved {title}", lambda: db.execute(sql, (title,)).fetchone() is not None
        )
        [(source, token)] = db.execute(sql, (title,)).fetchall()
        if source != key:
            raise AssertionError(f"Unexpected source key: {source}")
    desktop.wait("detail preview", lambda: min(desktop.pixels(1228, 118, 60, 8)) < 100)
    print(f"Registration passed: {title}")
    return citation_id(token)


def check_shortcuts(desktop):
    # Both columns render over an otherwise blank part of the empty list.
    def visible():
        return all(min(desktop.pixels(x, 260, 380, 75)) < 100 for x in (365, 800))

    # The text fades before the modal releases pointer input. Wait for the
    # shadow and backdrop to clear before clicking into the registration form.
    def background():
        return desktop.pixels(310, 300, 120, 30)

    original = background()
    desktop.click(1572, 31)
    desktop.wait("keyboard shortcuts dialog", visible)
    desktop.key("Escape")
    desktop.wait("keyboard shortcuts dismissed", lambda: background() == original)
    print("Keyboard shortcuts and Escape passed")


def cancel_trash(desktop):
    def danger_on_left():
        red, _, blue = desktop.pixels(846, 471, 1, 1)
        return red - blue > 100

    for key in ("Escape", "Return", None):
        desktop.right_click(540, 265)
        desktop.wait("trash menu", lambda: min(desktop.pixels(552, 524, 80, 12)) < 80)
        desktop.click(607, 529)
        desktop.wait("trash confirmation on left", danger_on_left)
        if key:
            desktop.key(key)  # Enter without moving focus must be safe.
        else:
            desktop.click(995, 483)  # Cancel on the right
        desktop.wait("confirmation dismissed", lambda: not danger_on_left())

    with closing(sqlite3.connect(desktop.db.as_uri() + "?mode=ro", uri=True)) as db:
        if db.execute("SELECT 1 FROM trash").fetchone():
            raise AssertionError("Cancelling moved a reference to the trash")
    print("Prompt button order, safe default and Escape passed")


def search_and_copy(desktop, title, key):
    desktop.copy("pending")
    desktop.key("ctrl+f")
    desktop.type(title)
    desktop.key("Return")

    def copy_result():
        # The search worker may still be loading. Always select from the top.
        desktop.key("ctrl+f", "Down", "ctrl+c")
        return desktop.clipboard() == key

    desktop.wait(f"copied citation key {key} after restart", copy_result)
    print(f"Search and copy passed: {title} -> {key}")


def pilot(desktop, case):
    print(f"DRIVER pid={os.getpid()}", flush=True)
    first, second = ("alpine", "ridge"), ("boreal", "forest")
    with desktop.start():
        desktop.wait(
            "sort control in empty library",
            lambda: min(desktop.pixels(362, 194, 65, 12)) < 100,
        )
        if case == "pilot-exit":
            desktop.app.terminate()
            desktop.wait("unexpected exit", lambda: False)
        if case == "pilot-timeout":
            desktop.wait_timeout = 0.2
            desktop.wait("forced deadline", lambda: False)
        ridge = register(desktop, *first)
        desktop.click(1535, 91)
        forest = register(desktop, *second)
        if ridge == forest:
            raise AssertionError("Distinct references share a citation ID")

    with desktop.start(path=desktop.db):
        with closing(sqlite3.connect(desktop.db.as_uri() + "?mode=ro", uri=True)) as db:
            rows = db.execute(
                "SELECT w.title, w.citation_key, c.token FROM works w "
                "LEFT JOIN citation_ids c ON c.work_id = w.id ORDER BY w.title"
            ).fetchall()
            if [(t, k, citation_id(v)) for t, k, v in rows] != [
                (*first, ridge),
                (*second, forest),
            ]:
                raise AssertionError("Unexpected identity after restart")
        if case == "pilot-wrong":
            desktop.wait_timeout = 1
        search_and_copy(desktop, first[0], forest if case == "pilot-wrong" else ridge)
        search_and_copy(desktop, second[0], forest)
    print("PASS library.pilot", flush=True)


def exercise(desktop):
    from test_views_e2e import reopen_view, save_view, sort_titles

    first, second = ("alpine", "ridge"), ("boreal", "forest")
    with desktop.start():
        desktop.wait(
            "sort control in empty library",
            lambda: min(desktop.pixels(362, 194, 65, 12)) < 100,
        )
        check_shortcuts(desktop)
        ridge = register(desktop, *first)
        cancel_trash(desktop)
        desktop.click(1535, 91)  # New reference
        forest = register(desktop, *second)
        if ridge == forest:
            raise AssertionError("Distinct references share a citation ID")

    with desktop.start(path=desktop.db):
        sort_titles(desktop, ridge, forest)
        # Two distinct queries and keys prevent a stale clipboard from passing.
        search_and_copy(desktop, first[0], ridge)
        search_and_copy(desktop, second[0], forest)
        save_view(desktop, second[0])

    with desktop.start(path=desktop.db):
        reopen_view(desktop, ridge, forest)
    return ridge, forest


@contextmanager
def running(*command):
    with subprocess.Popen(command, cwd=Path.home()) as process:
        try:
            yield process
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()


def output(*command, check=True):
    return subprocess.run(
        command, stdout=subprocess.PIPE, timeout=5, check=check
    ).stdout


def xdo(*args):
    return output("xdotool", *args).decode().strip()


class Desktop:
    wait_timeout = 25

    def __init__(self, binary):
        self.binary = binary
        self.db = Path.home() / "library.sqlite3"
        self.config = Path(os.environ["SCRINIUM_CONFIG_DIR"]) / "config.toml"
        self.app = None

    def wait(self, description, condition):
        deadline = time.monotonic() + self.wait_timeout
        while time.monotonic() < deadline:
            if self.app and self.app.poll() is not None:
                raise AssertionError(f"App exited while waiting for {description}")
            if condition():
                return
            time.sleep(0.1)
        raise AssertionError(f"Timed out waiting for {description}")

    @contextmanager
    def start(self, path=None):
        args = [self.db] if path is None else ["--open-existing", path]
        with running(self.binary, *args) as self.app, capture_failure():
            if os.environ.get("SCRINIUM_E2E_SUITE", "").startswith("pilot"):
                print(f"APP pid={self.app.pid}", flush=True)
            self.wait(
                "visible library window",
                lambda: output(
                    "xdotool",
                    "search",
                    "--onlyvisible",
                    "--name",
                    "^Scrinium Bib - ",
                    check=False,
                ),
            )
            self.wait(
                "rendered header",
                lambda: len(set(self.pixels(90, 18, 112, 28))) > 16,
            )
            yield
            # Ask dwm to send WM_DELETE_WINDOW. A crash or unsaved dialog must fail.
            self.key("alt+shift+c")
            if self.app.wait(timeout=15) != 0:
                raise AssertionError("Library window did not close cleanly")
        self.app = None

    def window(self):
        return xdo("getactivewindow")

    def open_manuscript_preview(self, library):
        # The menu is rendered asynchronously. Its first two label characters
        # are over an empty gutter when the menu is closed.
        def visible():
            return len(set(self.pixels(1180, 179, 33, 16))) > 16

        self.wait("library ready for the menu", lambda: not visible())
        self.click(1250, 30)
        self.wait("manuscript preview menu item", visible)
        self.click(1290, 185)
        self.wait("manuscript preview window", lambda: self.window() != library)

    def open_settings(self):
        self.click(1520, 31)

    def open_style_manager(self):
        # The library header, distinct from the editor and citation list toolbars.
        self.click(1386, 31)

    def toolbar_background(self):
        # Above the buttons, independent of the active project loading or
        # changing its caption during startup.
        return self.pixels(10, 6, 3, 3)

    def pixels(self, x, y, width, height):
        data = output(
            "magick",
            "import",
            "-window",
            self.window(),
            "-crop",
            f"{width}x{height}+{x}+{y}",
            "-depth",
            "8",
            "rgb:-",
        )
        if len(data) != width * height * 3:
            raise AssertionError("Unexpected active window geometry")
        return data

    def error_visible(self, x, y, width, height):
        rgb = self.pixels(x, y, width, height)
        return any(r - b > 90 for r, b in zip(rgb[::3], rgb[2::3], strict=True))

    def key(self, *keys):
        xdo("key", "--delay", "70", *keys)

    def click(self, x, y):
        xdo("mousemove", "--window", self.window(), str(x), str(y), "click", "1")

    def right_click(self, x, y):
        xdo("mousemove", "--window", self.window(), str(x), str(y), "click", "3")

    def shift_click(self, x, y):
        xdo("keydown", "Shift_L")
        try:
            self.click(x, y)
        finally:
            xdo("keyup", "Shift_L")

    def drag(self, start_x, end_x, y):
        window = self.window()
        xdo("mousemove", "--window", window, str(start_x), str(y))
        xdo("mousedown", "1")
        try:
            xdo("mousemove", "--window", window, str(end_x), str(y))
        finally:
            xdo("mouseup", "1")

    def type(self, text):
        xdo("type", "--delay", "30", text)

    def copy(self, text):
        subprocess.run(
            ["xclip", "-selection", "clipboard", "-in"],
            input=text.encode(),
            timeout=5,
            check=True,
        )

    def clipboard(self):
        return output(
            "xclip",
            "-selection",
            "clipboard",
            "-out",
            "-target",
            "UTF8_STRING",
            check=False,
        ).decode()


def check_retired_commands(binary):
    # A stale installation must not launch the library or treat an option as
    # the path of a new database. Refuse it even without a desktop session.
    for command in (
        "--word-pick",
        "--word-picker-preview",
        "--writer",
        "--writer-sample",
    ):
        result = subprocess.run(
            [binary, command],
            check=False,
            env={**os.environ, "GPUI_HEADLESS": "1"},
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=10,
        )
        if result.returncode != 2:
            raise AssertionError(f"Retired command was accepted: {command}")


@contextmanager
def capture_failure():
    """Capture only the isolated screen, before the app is torn down."""
    try:
        yield
    except Exception:
        if "SCRINIUM_E2E_SUITE" in os.environ:
            try:
                output(
                    "magick",
                    "import",
                    "-window",
                    "root",
                    str(Path.home() / "failure.png"),
                )
            except (OSError, subprocess.SubprocessError) as exc:
                print(f"Screenshot unavailable: {exc}", file=sys.stderr)
        raise


def run(binary, suite):
    from test_analysis_e2e import exercise_analysis
    from test_appraisal_e2e import exercise_appraisal
    from test_commands_e2e import exercise_commands
    from test_discovery_e2e import exercise_discovery
    from test_extraction_e2e import exercise_extraction
    from test_font_e2e import exercise_font
    from test_language_e2e import exercise_language
    from test_licenses_e2e import exercise_licenses
    from test_odt_drafts import exercise_odt
    from test_output_e2e import exercise_output
    from test_project_scan_e2e import exercise_repair
    from test_projects_e2e import exercise_projects, word_project
    from test_recovery_e2e import exercise_recovery, exercise_updates
    from test_research_e2e import exercise_research
    from test_review_e2e import exercise_review
    from test_sidebar_e2e import exercise_sidebar
    from test_theme_e2e import exercise_theme
    from test_word_documents import exercise_documents, exercise_panel
    from test_word_drafts import exercise_draft_panel, exercise_drafts
    from test_word_find import exercise_find
    from test_word_scroll import exercise_scroll
    from test_workspace_e2e import exercise_workspace
    from test_writing_e2e import exercise_writing

    desktop = Desktop(binary)
    if suite == "library":
        check_retired_commands(desktop.binary)
    if b"window id" in output("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"):
        raise AssertionError("Refusing to use an existing window manager")
    with running("dwm") as manager:
        desktop.wait(
            "window manager",
            lambda: (
                b"window id" in output("xprop", "-root", "_NET_SUPPORTING_WM_CHECK")
            ),
        )
        if manager.poll() is not None:
            raise AssertionError("Failed to launch an isolated window manager")
        desktop.key("alt+m")  # Give the app and each dialog the full 1600x890.
        if suite.startswith("pilot"):
            return pilot(desktop, suite)
        if suite == "library":
            # Keep the saved view, export registration and restore in one DB.
            ridge, forest = exercise(desktop)
            exercise_workspace(desktop)
            exercise_research(desktop)
            exercise_discovery(desktop)
            exercise_analysis(desktop)
            exercise_review(desktop)
            exercise_appraisal(desktop)
            exercise_extraction(desktop)
            exercise_projects(desktop, ridge, forest)
            exercise_output(desktop)
            exercise_sidebar(desktop)
            exercise_writing(desktop, ridge)
            exercise_recovery(desktop)
            exercise_updates(desktop)
        else:
            exercise_panel(desktop)
            exercise_commands(desktop)
            exercise_repair(desktop)
            word_project(desktop)
            word_project(desktop, "odt")
            exercise_documents(desktop.binary, Path.home())
            root = Path.home() / "add-in-free"
            exercise_drafts(desktop.binary, root)
            exercise_draft_panel(desktop, root)
            exercise_find(desktop, root)
            exercise_scroll(desktop, root)
            exercise_odt(desktop, Path.home() / "odt-draft")
            exercise_licenses(desktop)
            exercise_theme(desktop)
            exercise_font(desktop)
            exercise_language(desktop)


def private_display(binary, run_tests, *, framebuffer=False, extra_args=()):
    """Re-enter this CLI only inside a fresh Xvfb and a temporary user profile."""
    script = str(Path(sys.argv[0]).resolve(strict=True))
    if os.environ.pop("SCRINIUM_XVFB_ENTRY", None) == script:
        return run_tests()
    return launch_display(
        binary, script, framebuffer=framebuffer, extra_args=extra_args
    )


def launch_display(
    binary, script, *, framebuffer=False, extra_args=(), suite=None, reports=None
):
    with TemporaryDirectory() as tmp:
        # Neither a developer's library nor their display or clipboard is accessible
        # via the inherited session. Only forward the Nix runtime dependencies.
        env = {
            key: os.environ[key]
            for key in ("PATH", "LD_LIBRARY_PATH", "FONTCONFIG_FILE")
        }
        env.update(
            HOME=tmp,
            SCRINIUM_XVFB_ENTRY=script,
            SCRINIUM_CONFIG_DIR=f"{tmp}/scrinium",
            XDG_CONFIG_HOME=f"{tmp}/config",
            XDG_CACHE_HOME=f"{tmp}/cache",
            XDG_DATA_HOME=f"{tmp}/data",
            XDG_STATE_HOME=f"{tmp}/state",
            XDG_RUNTIME_DIR=tmp,
            XDG_SESSION_TYPE="x11",
            VK_DRIVER_FILES=os.environ["SCRINIUM_TEST_VULKAN"],
            PYTHONDONTWRITEBYTECODE="1",
            PYTHONUNBUFFERED="1",
            LC_ALL="C.UTF-8",
        )
        # A delayed synthetic keyup must not type extra characters into dialogs.
        server = "-screen 0 1602x911x24 -nolisten tcp -noreset -r"
        if framebuffer:
            server += f" -fbdir {tmp}"
        if suite:
            env.update(
                SCRINIUM_E2E_SUITE=suite, LP_NUM_THREADS="2", MAGICK_THREAD_LIMIT="1"
            )
        # Our pinned --auto-display waits on Xvfb's -displayfd. Each server
        # gets a free display atomically, without the legacy startup delay.
        log = reports / f"{suite}.log" if reports else None
        with log.open("w") if log else nullcontext() as stream:
            result = subprocess.run(
                [
                    "xvfb-run",
                    "--auto-display",
                    "--wait=0",
                    "-s",
                    server,
                    sys.executable,
                    script,
                    binary.resolve(strict=True),
                    *extra_args,
                ],
                cwd=Path(__file__).resolve().parent,
                env=env,
                stdout=stream,
                stderr=subprocess.STDOUT if stream else None,
                check=False,
            )
        if log:
            print(log.read_text(errors="replace"), end="", flush=True)
            image = Path(tmp) / "failure.png"
            if result.returncode and image.is_file() and not image.is_symlink():
                log.with_suffix(".png").write_bytes(image.read_bytes())
        return result.returncode


SUITES = ("library", "manuscripts")


def run_suites(binary, jobs, reports):
    # Only the launchers run on threads. All input, GUI and clipboard work
    # is done by independent Python processes with private homes and X servers.
    def launch(name):
        start = time.monotonic()
        status = launch_display(
            binary, Path(__file__).resolve(), suite=name, reports=reports
        )
        print(
            f"E2E suite={name} exit={status} seconds={time.monotonic() - start:.2f}",
            flush=True,
        )
        return status

    start = time.monotonic()
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        statuses = list(pool.map(launch, SUITES))
    failed = sum(status != 0 for status in statuses)
    print(
        f"E2E jobs={jobs} failed={failed} seconds={time.monotonic() - start:.2f}",
        flush=True,
    )
    return int(failed != 0)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument(
        "--jobs",
        type=int,
        metavar="{1,2}",
        default=os.environ.get("SCRINIUM_E2E_JOBS", "2"),
    )
    parser.add_argument(
        "--pilot", choices=("pilot", "pilot-exit", "pilot-timeout", "pilot-wrong")
    )
    parser.add_argument("--reports", type=Path)
    args = parser.parse_args()
    # argparse skips choices for a default taken from the environment.
    if args.jobs not in (1, 2):
        parser.error("--jobs / SCRINIUM_E2E_JOBS must be 1 or 2")
    if os.environ.pop("SCRINIUM_XVFB_ENTRY", None) == str(Path(__file__).resolve()):
        suite = os.environ["SCRINIUM_E2E_SUITE"]
        if suite not in (
            *SUITES,
            "pilot",
            "pilot-exit",
            "pilot-timeout",
            "pilot-wrong",
        ):
            parser.error("Unknown desktop suite")
        return run(args.binary, suite)
    if args.pilot:
        args.reports.mkdir(parents=True, exist_ok=True)
        return launch_display(
            args.binary,
            Path(__file__).resolve(),
            suite=args.pilot,
            reports=args.reports,
        )
    root = Path("target/e2e")
    root.mkdir(parents=True, exist_ok=True)
    reports = Path(mkdtemp(dir=root, prefix=f"jobs-{args.jobs}-"))
    print(f"E2E reports: {reports}", flush=True)
    return run_suites(args.binary, args.jobs, reports)


if __name__ == "__main__":
    sys.exit(main())
