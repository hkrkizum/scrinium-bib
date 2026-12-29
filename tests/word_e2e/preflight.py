"""Read-only checks for an explicitly selected, already registered Word trial."""

import hashlib
import mmap
import os
import re
import sqlite3
import sys
from contextlib import closing
from dataclasses import dataclass
from pathlib import Path

from .saved import TITLES

PROGID = "Scrinium.Word.Probe"
CLSID = "{9C0E254A-1DC3-4F77-93CE-F73B1BB0765D}"
CLASS = rf"Software\Classes\CLSID\{CLSID}"
PROG = rf"Software\Classes\{PROGID}"
ADDIN = rf"Software\Microsoft\Office\Word\Addins\{PROGID}"


@dataclass(frozen=True)
class Trial:
    exe: Path
    dll: Path
    database: Path
    library_id: str
    exe_sha256: str
    dll_sha256: str


def require_no_word() -> None:
    """Do not attach to, close, or otherwise interact with existing documents."""
    import psutil

    for process in psutil.process_iter(attrs=["name"]):
        if (process.info["name"] or "").lower() in {"winword.exe", "scrinium-bib.exe"}:
            raise RuntimeError("Close Word and Scrinium Bib before starting the trial")


def _registration():
    import winreg

    def read(key, name):
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as handle:
            value, kind = winreg.QueryValueEx(handle, name)
            if kind != winreg.REG_SZ:
                raise RuntimeError("Unexpected registration value type")
            return value

    for key in (CLASS, PROG, ADDIN):
        try:
            with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, key):
                raise RuntimeError("Conflicting system-wide Scrinium registration")
        except FileNotFoundError:
            continue
    if (
        read(CLASS, "ScriniumOwner") != "Scrinium.Managed.Word.1"
        or read(CLASS + r"\ProgID", "") != PROGID
        or read(PROG + r"\CLSID", "") != CLSID
        or read(CLASS + r"\InprocServer32", "ThreadingModel") != "Apartment"
        or read(ADDIN, "FriendlyName") != "Scrinium Word Probe"
    ):
        raise RuntimeError("Expected a managed Scrinium Word registration")
    return (
        Path(read(CLASS, "ScriniumExe")),
        Path(read(CLASS + r"\InprocServer32", "")),
        Path(read(CLASS, "ScriniumDatabase")),
        read(CLASS, "ScriniumLibraryId"),
    )


def _fixture(database: Path, library_id: str) -> None:
    # Immutable mode avoids creating SQLite sidecars. Do not ignore pending writes.
    for suffix in ("-wal", "-journal"):
        sidecar = database.with_name(database.name + suffix)
        if sidecar.exists() and sidecar.stat().st_size:
            raise RuntimeError("Close Scrinium and checkpoint the trial database first")
    uri = database.as_uri() + "?mode=ro&immutable=1"
    try:
        with closing(sqlite3.connect(uri, uri=True)) as db:
            db.execute("PRAGMA trusted_schema=OFF")
            tables = db.execute("""
                SELECT count(*) FROM sqlite_schema WHERE type='table'
                AND name IN ('word_identity','works','authors','trash')
            """).fetchone()
            if tables != (4,):
                raise RuntimeError("Expected a registered trial database")
            identity = db.execute(
                "SELECT singleton, identity FROM word_identity LIMIT 2"
            ).fetchall()
            if identity != [(1, library_id)] or not re.fullmatch(
                "[0-9a-fA-F]{32}", library_id
            ):
                raise RuntimeError("Word library identity mismatch")
            rows = db.execute("""
                SELECT w.citation_key, w.title, w.kind, w.year, w.container_title,
                       w.doi, a.position, a.family, a.given_name, a.organization
                FROM works w LEFT JOIN authors a ON a.work_id=w.id
                ORDER BY w.citation_key LIMIT 3
            """).fetchall()
            expected = [
                (
                    key,
                    TITLES[name],
                    "article-journal",
                    2024,
                    "Journal of Imaginary Libraries",
                    None,
                    0,
                    "Kiri",
                    "Nao",
                    None,
                )
                for key, name in (("TrialA", "Aster"), ("TrialB", "Birch"))
            ]
            if rows != expected or db.execute("SELECT 1 FROM trash LIMIT 1").fetchone():
                raise RuntimeError(
                    "Expected only the two unchanged WordTrial.bib samples"
                )
    except sqlite3.Error:
        raise RuntimeError("Cannot read the bound trial schema") from None


def _verify(folder, local, exe, dll, database, library_id) -> Trial:
    if (
        exe != folder / "scrinium-bib.exe"
        or database.name != "trial.sqlite3"
        or database.parent not in {folder, folder.parent}
        or dll.parent.parent != local / "Scrinium" / "Word"
        or dll.name != "scrinium_word.dll"
    ):
        raise RuntimeError("Registration does not match the requested trial paths")
    for path in (exe, dll, database):
        if not path.is_file() or path.resolve(strict=True) != path:
            raise RuntimeError("Missing or redirected trial file")
    _fixture(database, library_id)
    payload = dll.read_bytes()
    digest = hashlib.sha256(payload).hexdigest()
    if not payload or dll.parent.name != f"sha256-{digest}":
        raise RuntimeError("Registered DLL does not match its installation hash")
    with (
        exe.open("rb") as app,
        mmap.mmap(app.fileno(), 0, access=mmap.ACCESS_READ) as image,
    ):
        if image.find(payload) == -1:
            raise RuntimeError("Registered DLL is not embedded in the trial executable")
        app_digest = hashlib.sha256(image).hexdigest()
    return Trial(exe, dll, database, library_id, app_digest, digest)


def _fixed(path):
    import win32file

    drive_fixed = 3
    path = Path(str(path).removeprefix("\\\\?\\"))
    if (
        not path.is_absolute()
        or not re.fullmatch("[a-zA-Z]:", path.drive)
        or ".." in path.parts
        or win32file.GetDriveType(path.anchor) != drive_fixed
    ):
        raise RuntimeError("Expected local trial files on a fixed Windows drive")
    return path


def preflight(trial_dir: Path) -> Trial:
    """Fail closed before starting Word. Never install, enable, or rebind anything."""
    if sys.platform != "win32" or sys.maxsize <= 2**32:
        raise RuntimeError("Word E2E requires 64-bit Python on Windows")
    require_no_word()
    try:
        exe, dll, database, library_id = _registration()
        return _verify(
            _fixed(trial_dir.absolute()),
            _fixed(Path(os.environ["LOCALAPPDATA"])),
            _fixed(exe),
            _fixed(dll),
            _fixed(database),
            library_id,
        )
    except (KeyError, ValueError, OSError):
        raise RuntimeError(
            "Check the trial files and per-user Word registration"
        ) from None
