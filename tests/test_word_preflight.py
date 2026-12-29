"""Use synthetic files. Never inspect the runner's real Office registration."""

import hashlib
import sqlite3
import sys
import tempfile
import unittest
from contextlib import nullcontext
from pathlib import Path, PureWindowsPath
from unittest.mock import Mock, patch

from word_e2e import preflight as pf


class TrialChecks(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.folder = self.root / "trial with spaces"
        self.folder.mkdir()
        self.exe = self.folder / "scrinium-bib.exe"
        self.exe.write_bytes(b"exe<test dll>")
        self.db = self.folder / "trial.sqlite3"
        self.identity = "ac" * 16
        self.sql("""
            CREATE TABLE word_identity(singleton,identity);
            CREATE TABLE works(id,citation_key,kind,title,year,container_title,doi);
            CREATE TABLE authors(work_id,position,family,given_name,organization);
            CREATE TABLE trash(work_id);
            INSERT INTO word_identity VALUES(1,'acacacacacacacacacacacacacacacac');
            INSERT INTO works VALUES(41,'TrialA','article-journal',
                'Aster: A fictional study of blue bookmarks',2024,
                'Journal of Imaginary Libraries',NULL),
                (97,'TrialB','article-journal',
                'Birch: A fictional survey of paper maps',2024,
                'Journal of Imaginary Libraries',NULL);
            INSERT INTO authors VALUES(41,0,'Kiri','Nao',NULL),(97,0,'Kiri','Nao',NULL);
        """)
        digest = hashlib.sha256(b"test dll").hexdigest()
        self.dll = (
            self.root / "Scrinium" / "Word" / f"sha256-{digest}" / "scrinium_word.dll"
        )
        self.dll.parent.mkdir(parents=True)
        self.dll.write_bytes(b"test dll")

    def sql(self, sql):
        connection = sqlite3.connect(self.db)
        try:
            connection.executescript(sql)
        finally:
            connection.close()

    def verify(self):
        return pf._verify(
            self.folder, self.root, self.exe, self.dll, self.db, self.identity
        )

    def test_read_only_and_accept_reused_trial_in_parent(self):
        first = self.db.read_bytes()
        result = self.verify()
        self.assertEqual(result.library_id, self.identity)
        self.assertEqual(
            result.exe_sha256, hashlib.sha256(self.exe.read_bytes()).hexdigest()
        )
        self.assertEqual(
            result.dll_sha256, hashlib.sha256(self.dll.read_bytes()).hexdigest()
        )
        self.assertEqual(self.db.read_bytes(), first)
        self.assertEqual(set(self.folder.iterdir()), {self.db, self.exe})
        self.db = self.db.rename(self.root / "trial.sqlite3")
        self.assertEqual(self.verify().database, self.db)

    def test_reject_wrong_binding_and_non_trial_library(self):
        self.identity = "f" * 32
        with self.assertRaisesRegex(RuntimeError, "identity"):
            self.verify()
        self.identity = "ac" * 16
        self.db = self.db.rename(self.folder / "production.sqlite3")
        with self.assertRaises(RuntimeError):
            self.verify()
        self.db = self.db.rename(self.folder / "trial.sqlite3")
        self.folder = self.root
        with self.assertRaises(RuntimeError):
            self.verify()

    def test_wrong_or_unregistered_fixture(self):
        original = self.db.read_bytes()
        for stmt in (
            "UPDATE works SET year=2025",
            "INSERT INTO works SELECT * FROM works WHERE id=41",
            "UPDATE authors SET family='Different'",
            "INSERT INTO trash VALUES(41)",
            "DELETE FROM word_identity",
            """
            ALTER TABLE word_identity RENAME TO aliases;
            CREATE VIEW word_identity AS SELECT * FROM aliases;
            """,
            "DROP TABLE word_identity",
        ):
            with self.subTest(stmt=stmt):
                self.db.write_bytes(original)
                self.sql(stmt)
                with self.assertRaises(RuntimeError):
                    self.verify()

    def test_refuse_stale_sqlite_data(self):
        Path(str(self.db) + "-wal").write_bytes(b"uncheckpointed")
        with self.assertRaises(RuntimeError):
            self.verify()

    def test_refuse_stale_binaries_and_moved_dll(self):
        self.exe.write_bytes(b"exe<other dll>")
        with self.assertRaises(RuntimeError):
            self.verify()
        self.dll.write_bytes(b"other dll")
        with self.assertRaises(RuntimeError):
            self.verify()
        self.exe.write_bytes(b"exe<test dll>")
        self.dll.write_bytes(b"test dll")
        self.dll = self.dll.rename(self.folder / self.dll.name)
        with self.assertRaises(RuntimeError):
            self.verify()

    def test_conflicting_or_foreign_registrations(self):
        values = {
            (pf.CLASS, "ScriniumOwner"): "Scrinium.Managed.Word.1",
            (pf.CLASS, "ScriniumExe"): str(self.exe),
            (pf.CLASS, "ScriniumDatabase"): str(self.db),
            (pf.CLASS, "ScriniumLibraryId"): self.identity,
            (pf.CLASS + r"\InprocServer32", ""): str(self.dll),
            (pf.CLASS + r"\InprocServer32", "ThreadingModel"): "Apartment",
            (pf.CLASS + r"\ProgID", ""): pf.PROGID,
            (pf.PROG + r"\CLSID", ""): pf.CLSID,
            (pf.ADDIN, "FriendlyName"): "Scrinium Word Probe",
        }
        reg = Mock()

        def open_key(hive, key):
            if hive == reg.HKEY_LOCAL_MACHINE:
                raise FileNotFoundError()
            self.assertEqual(hive, reg.HKEY_CURRENT_USER)
            return nullcontext(key)

        reg.OpenKey.side_effect = open_key
        reg.QueryValueEx.side_effect = lambda key, field: (
            values[key, field],
            reg.REG_SZ,
        )
        with patch.dict(sys.modules, {"winreg": reg}):
            self.assertEqual(
                pf._registration(),
                (self.exe, self.dll, self.db, self.identity),
            )
            for key in (
                (pf.CLASS, "ScriniumOwner"),
                (pf.CLASS + r"\InprocServer32", "ThreadingModel"),
                (pf.ADDIN, "FriendlyName"),
            ):
                with (
                    self.subTest(key=key),
                    patch.dict(values, {key: "foreign"}),
                    self.assertRaises(RuntimeError),
                ):
                    pf._registration()
            reg.OpenKey.side_effect = lambda hive, key: nullcontext(key)
            with self.assertRaisesRegex(RuntimeError, "system-wide"):
                pf._registration()

    def test_allow_only_fixed_local_drive_paths(self):
        files = Mock()
        files.GetDriveType.return_value = 3
        with (
            patch.dict(sys.modules, {"win32file": files}),
            patch.object(pf, "Path", PureWindowsPath),
        ):
            self.assertEqual(
                pf._fixed(r"\\?\C:\Trial\scrinium-bib.exe"),
                PureWindowsPath(r"C:\Trial\scrinium-bib.exe"),
            )
            for path in (r"\\remote\share\trial", r"C:\trial\..\other", r"trial"):
                with self.assertRaises(RuntimeError):
                    pf._fixed(path)
            files.GetDriveType.return_value = 4
            with self.assertRaises(RuntimeError):
                pf._fixed(r"Z:\trial")

    def test_existing_word_process_stops_before_any_attempt_to_launch(self):
        psutil = Mock()
        psutil.process_iter.return_value = [Mock(info={"name": "WinWord.EXE"})]
        with patch.dict(sys.modules, {"psutil": psutil}):
            with self.assertRaisesRegex(RuntimeError, "Word"):
                pf.require_no_word()
            psutil.process_iter.return_value = [Mock(info={"name": "other.exe"})]
            pf.require_no_word()

    def test_refuse_non_windows_before_reading_the_registry(self):
        with (
            patch.object(sys, "platform", "linux"),
            self.assertRaisesRegex(RuntimeError, "Windows"),
        ):
            pf.preflight(self.folder)


if __name__ == "__main__":
    unittest.main()
