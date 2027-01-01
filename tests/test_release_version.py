"""Exercise the version task offline without writing to the checkout."""

import subprocess
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

SCRIPT = Path(__file__).resolve().parents[1] / "scripts/release_version.py"
OLD = "0.11.3"
NEXT = "0.11.4-rc.1"
EXTERNAL = f'[[package]]\nname = "other"\nversion = "{OLD}"\nsource = "registry+https://example.invalid"\n'


class ReleaseVersion(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.write(
            "Cargo.toml",
            '[workspace]\nmembers = ["crates/core"]\n[workspace.package]\n'
            f'version = "{OLD}"\n[workspace.dependencies.other]\nversion = "{OLD}"\n',
        )
        self.write(
            "crates/core/Cargo.toml",
            '[package]\nname = "core"\nversion.workspace = true\n',
        )
        self.write(
            "dist-workspace.toml",
            f'[package]\nversion    = "{OLD}"  # release\n',
        )
        core = f'[[package]]\nname = "core"\nversion = "{OLD}"\n'
        self.write("Cargo.lock", "version = 4\n" + core + EXTERNAL)
        for name in (
            "scrinium-bib",
            "reference-pdf",
            "reference-inference",
            "reference-runtime",
            "docx-compare",
            "pdf-compare",
            "inference-compare",
        ):
            version = "0.0.0" if name.endswith("-compare") else OLD
            manifest = (
                f'[workspace]\n[package]\nname = "{name}"\nversion = "{version}"\n'
            )
            lock = f'version = 4\n[[package]]\nname = "{name}"\nversion = "{version}"\n'
            if name in ("scrinium-bib", "docx-compare"):
                manifest += '[dependencies]\ncore = { path = "../core" }\n'
                lock += 'dependencies = ["core"]\n' + core
            self.write(f"crates/{name}/Cargo.toml", manifest)
            self.write(f"crates/{name}/Cargo.lock", lock + EXTERNAL)

    def write(self, name, content):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content.encode())

    def files(self):
        return {
            p.relative_to(self.root).as_posix(): p.read_bytes()
            for p in self.root.rglob("*")
            if p.is_file()
        }

    def run_task(self, *args, ok=True):
        before = self.files()
        result = subprocess.run(
            [sys.executable, "-B", SCRIPT, *args],
            cwd=self.root,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(result.returncode == 0, ok, result.stderr)
        if not ok or args == ("check",):
            self.assertEqual(self.files(), before)
        return result.stderr

    def test_round_trip_preserves_external_versions_and_formatting(self):
        before = self.files()
        self.run_task("check")
        self.run_task("bump", NEXT)
        self.run_task("check")
        after = self.files()
        for name, data in after.items():
            if name.endswith(".lock"):
                self.assertTrue(data.endswith(EXTERNAL.encode()))
            if name.endswith("Cargo.toml") and "-compare/" in name:
                self.assertEqual(data, before[name])
        self.assertIn(
            f'version    = "{NEXT}"  # release'.encode(), after["dist-workspace.toml"]
        )
        for package in ("reference-inference", "reference-runtime"):
            for filename in ("Cargo.toml", "Cargo.lock"):
                self.assertIn(NEXT.encode(), after[f"crates/{package}/{filename}"])
        self.assertIn(NEXT.encode(), after["crates/docx-compare/Cargo.lock"])
        self.assertIn(b'version = "0.0.0"', after["crates/docx-compare/Cargo.lock"])
        self.assertTrue(after["Cargo.toml"].endswith(f'version = "{OLD}"\n'.encode()))
        self.run_task("bump", OLD)
        self.assertEqual(self.files(), before)

    def test_drift_is_detected_in_every_mirror(self):
        for name in (
            "dist-workspace.toml",
            "crates/reference-pdf/Cargo.toml",
            "crates/reference-inference/Cargo.toml",
            "crates/reference-inference/Cargo.lock",
            "crates/reference-runtime/Cargo.toml",
            "crates/reference-runtime/Cargo.lock",
            "crates/scrinium-bib/Cargo.toml",
            "crates/docx-compare/Cargo.lock",
            "Cargo.lock",
        ):
            with self.subTest(name=name):
                path = self.root / name
                original = path.read_bytes()
                path.write_bytes(original.replace(OLD.encode(), NEXT.encode(), 1))
                self.assertIn(name, self.run_task("check", ok=False))
                path.write_bytes(original)

    def test_invalid_or_incompatible_release_numbers_cannot_change_files(self):
        for bad in [
            "v1.2.3",
            "1.2",
            "1.2.03",
            "1.2.3-x..1",
            "1.2.3-01",
            "1.2.3+meta",
            "1.2.3\n",
            "1.2.3-",
            "65536.0.0",
            "1.65536.0",
            "1.2.65536",
            "1.2.3-" + "a" * 123,
        ]:
            with self.subTest(version=bad):
                self.run_task("bump", bad, ok=False)

    def test_limits_match_windows_resources_and_project_receipts(self):
        self.run_task("bump", "65535.65535.65535")
        self.run_task("bump", "1.2.3-" + "a" * 122)
        self.run_task("check")

    def test_unregistered_package_must_not_escape_synchronization(self):
        self.write("crates/future/Cargo.toml", '[package]\nname = "future"\n')
        self.assertIn("future", self.run_task("check", ok=False))

    def test_preflight_rejects_missing_lock_without_partial_writes(self):
        (self.root / "crates/pdf-compare/Cargo.lock").unlink()
        self.run_task("bump", NEXT, ok=False)

    def test_referenced_local_package_must_be_locked(self):
        path = self.root / "crates/docx-compare/Cargo.lock"
        text = path.read_text()
        path.write_text(
            text.replace(f'[[package]]\nname = "core"\nversion = "{OLD}"\n', "")
        )
        self.run_task("check", ok=False)

    def test_failed_write_restores_previous_files(self):
        with patch.object(sys, "path", [str(SCRIPT.parent), *sys.path]):
            import release_version

        a, b = self.root / "Cargo.toml", self.root / "Cargo.lock"
        changes = {p: (p.read_text(), "new") for p in (a, b)}
        before = self.files()
        actual = Path.replace

        def fail_second(tmp, path):
            if path == b:
                raise OSError("test failure")
            return actual(tmp, path)

        with patch.object(Path, "replace", fail_second), self.assertRaises(OSError):
            release_version.apply(changes)
        self.assertEqual(self.files(), before)

    def test_unversioned_paths_must_stay_within_the_repository(self):
        path = self.root / "crates/scrinium-bib/Cargo.toml"
        path.write_text(path.read_text().replace("../core", "../../vendor/core"))
        self.assertIn("core", self.run_task("check", ok=False))

    def test_member_version_and_path_pins_are_rejected(self):
        path = self.root / "crates/core/Cargo.toml"
        original = path.read_text()
        self.write(
            "crates/core/Cargo.toml",
            original.replace("version.workspace = true", f'version = "{OLD}"'),
        )
        self.run_task("check", ok=False)
        self.write("crates/core/Cargo.toml", original)
        self.write(
            "crates/scrinium-bib/Cargo.toml",
            (self.root / "crates/scrinium-bib/Cargo.toml")
            .read_text()
            .replace('path = "../core"', f'path = "../core", version = "{OLD}"'),
        )
        self.run_task("check", ok=False)


if __name__ == "__main__":
    unittest.main()
