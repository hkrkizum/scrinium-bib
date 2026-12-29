"""Linux-only Writer acceptance host. All operations target a private fixture."""

import os
import signal
import socket
import subprocess
from base64 import b64decode, b64encode
from contextlib import contextmanager, suppress
from pathlib import Path


def decode(value):
    return b64decode(value, validate=True).decode("utf-8")


class Host:
    def __init__(self, process):
        self.process = process

    def _exchange(self, command=None):
        if command is not None:
            self.process.stdin.write(command + "\n")
            self.process.stdin.flush()
        line = self.process.stdout.readline()
        if not line.endswith("\n"):
            raise ValueError("Incomplete Writer reply")
        return line[:-1]

    def expect(self, command, reply="OK"):
        if self._exchange(command) != reply:
            raise ValueError("Unexpected Writer acknowledgement")

    def read(self):
        fields = self._exchange("READ").split("\t")
        if len(fields) < 2 or len(fields) % 2 or fields[0] != "STATE":
            raise ValueError("Malformed Writer state")
        marks = {}
        for name, encoded in zip(fields[2::2], fields[3::2], strict=True):
            if not name or name in marks:
                raise ValueError("Ambiguous Writer mark")
            marks[name] = decode(encoded)
        return decode(fields[1]), marks

    def put(self, mark, value):
        self.expect(f"PUT\t{mark}\t{b64encode(value.encode()).decode('ascii')}")

    def save(self):
        self.expect("SAVE")


@contextmanager
def child(command, env, **streams):
    # Use a separate group for each launcher, including its descendants.
    with subprocess.Popen(command, start_new_session=True, env=env, **streams) as proc:
        try:
            yield proc
            if proc.wait(timeout=10) != 0:
                raise RuntimeError(f"Failed to shut down {command[0]}")
        finally:
            if proc.poll() is None:
                with suppress(ProcessLookupError):
                    os.killpg(proc.pid, signal.SIGKILL)


def expired(_signal, _frame):
    raise TimeoutError("Writer session timed out")


@contextmanager
def launch(path, reopen):
    root = path.parent
    jar = Path(os.environ.get("SCRINIUM_UNO_JAR", "/usr/share/java/libreoffice.jar"))
    if not jar.is_file():
        raise FileNotFoundError("Install liblibreoffice-java or set SCRINIUM_UNO_JAR")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    # Keep native Java and Writer isolated from the Nix shell's libraries,
    # the user's regular profile, and desktop/DBus sessions.
    env = {
        "PATH": os.environ["PATH"],
        "LANG": "C.UTF-8",
        "HOME": str(root),
        "TMPDIR": str(root),
        "SAL_USE_VCLPLUGIN": "svp",
    }
    writer = [
        os.environ.get("SCRINIUM_SOFFICE", "soffice"),
        "-env:UserInstallation=" + (root / "profile").as_uri(),
        "--headless",
        "--norestore",
        "--nodefault",
        "--nofirststartwizard",
        f"--accept=socket,host=127.0.0.1,port={port};urp;StarOffice.ComponentContext",
    ]
    bridge = [
        os.environ.get("SCRINIUM_JAVA", "java"),
        "-cp",
        jar,
        Path(__file__).with_name("WriterHost.java"),
        str(port),
        path,
        "reopen" if reopen else "new",
    ]
    with (
        child(writer, env, stdin=subprocess.DEVNULL),
        child(
            bridge,
            env,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
            encoding="ascii",
        ) as proc,
    ):
        previous = signal.signal(signal.SIGALRM, expired)
        try:
            signal.alarm(60)
            host = Host(proc)
            host.expect(None, "READY")
            yield host
            host.expect("CLOSE")
        finally:
            signal.alarm(0)
            signal.signal(signal.SIGALRM, previous)
