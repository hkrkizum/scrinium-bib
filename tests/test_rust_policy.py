"""Enforce safe Rust throughout repository-owned code."""

import subprocess
import tomllib
import unittest
from pathlib import Path

from rust_policy import check_manifest, check_source

FFI = Path("crates/reference-word-ffi")


class RustPolicy(unittest.TestCase):
    def test_workspace_layout(self):
        # A new package outside crates/ could bypass our workspace checks.
        files = subprocess.check_output(
            ["git", "ls-files", "--", "*Cargo.toml"], text=True
        ).splitlines()
        for name in files:
            if name != "Cargo.toml":
                self.assertEqual(Path(name).parent.parent, Path("crates"), name)

        for package in (
            "scrinium-bib",
            "reference-pdf",
            "reference-runtime",
            "reference-inference",
            "docx-compare",
            "pdf-compare",
            "inference-compare",
        ):
            path = Path("crates", package, "Cargo.toml")
            manifest = tomllib.loads(path.read_text(encoding="utf-8"))
            self.assertIn("workspace", manifest)
            self.assertEqual(manifest["package"]["name"], package)
            if package == "scrinium-bib":
                self.assertEqual(manifest["package"]["default-run"], package)
                self.assertIn("library", manifest["features"]["default"])

    def test_workspace_lints(self):
        tasks = tomllib.loads(Path("mise.toml").read_text())["tasks"]
        # A lightweight commit hook still covers every non-desktop lint.
        required = {name for name in tasks if name.startswith("lint:")}
        required.remove("lint:rust")
        self.assertLessEqual(required, set(tasks["lint"]["depends"]))
        self.assertIn("clippy:core", tasks["lint"]["depends"])
        for prefix, flag in (
            ("fmt:", "cargo fmt"),
            ("clippy:", "cargo clippy --locked"),
        ):
            commands = [
                line
                for name, task in tasks.items()
                if name.startswith(prefix)
                for line in (
                    [task["run"]]
                    if isinstance(task.get("run"), str)
                    else task.get("run", [])
                )
                if line.startswith(flag)
            ]
            for manifest in Path("crates").glob("*/Cargo.toml"):
                if "workspace" in tomllib.loads(manifest.read_text()):
                    self.assertTrue(
                        any(str(manifest) in cmd for cmd in commands), manifest
                    )

    def test_headless_workspaces_are_tested_without_launching_gpui(self):
        tasks = tomllib.loads(Path("mise.toml").read_text())["tasks"]
        self.assertIn("runtime:check", tasks["QA-full"]["depends"])
        check = tasks["runtime:check"]
        self.assertIn("clippy:runtime", check["depends"])
        for package in ("reference-inference", "reference-runtime"):
            path = f"crates/{package}/Cargo.toml"
            self.assertTrue(
                any(
                    cmd.startswith("cargo nextest run --locked") and path in cmd
                    for cmd in check["run"]
                ),
                path,
            )

    def test_dbus_uses_audited_registry_dependencies(self):
        lock = Path("crates/scrinium-bib/Cargo.lock").read_text(encoding="utf-8")
        for pkg in tomllib.loads(lock)["package"]:
            if pkg["name"] in ("zbus", "zvariant", "zgvariant"):
                with self.subTest(name=pkg["name"], version=pkg["version"]):
                    self.assertEqual(
                        pkg.get("source"),
                        "registry+https://github.com/rust-lang/crates.io-index",
                    )
                    self.assertIn("checksum", pkg)
                    # RUSTSEC-2026-0751 and RUSTSEC-2026-0752. Both zbus
                    # majors coexist in the Linux accessibility and portal stack.
                    version = tuple(map(int, pkg["version"].split(".")))
                    if pkg["name"] == "zgvariant":
                        self.assertGreaterEqual(version, (2, 1, 0))
                    if pkg["name"] == "zbus":
                        floor = (5, 19, 3) if version[0] == 5 else (6, 12, 0)
                        self.assertGreaterEqual(version, floor)

    def test_no_abi_exemption(self):
        exception = "#[allow(unsafe_code)]\nmod abi;"
        for path, source in [
            (FFI / "src/lib.rs", exception),
            (FFI / "src/abi/call.rs", "unsafe { invoke() }"),
            (FFI / "src/lib.rs", exception + "\nunsafe { invoke() }"),
            (FFI / "src/logic.rs", "#![allow(unsafe_code)]"),
            (FFI / "src/abi/object.rs", "unsafe impl Sync for Object {}"),
            (FFI / "src/abi/object.rs", "#[allow(clippy::undocumented_unsafe_blocks)]"),
            (FFI / "src/bin/probe.rs", "#[cfg_attr(windows, allow(unsafe_code))]"),
            (Path("crates/reference-domain/src/lib.rs"), exception),
        ]:
            with self.subTest(path=path), self.assertRaises(ValueError):
                check_source(path, source)

    def test_no_add_in_build(self):
        desktop = tomllib.loads(Path("crates/scrinium-bib/Cargo.toml").read_text())
        self.assertNotIn("word", desktop["features"])
        self.assertNotIn("word-preview", desktop.get("profile", {}))
        self.assertNotIn("reference-word-ffi", desktop.get("dependencies", {}))
        self.assertFalse((FFI / "Cargo.toml").exists())
        self.assertFalse(Path(".github/workflows/word.yml").exists())
        self.assertTrue(Path("crates/reference-word-docx/Cargo.toml").is_file())

    def test_workspace_cannot_relax_forbid(self):
        manifest = tomllib.loads(Path("Cargo.toml").read_text())
        manifest["workspace"]["lints"]["rust"]["unsafe_code"] = "deny"
        with self.assertRaises(ValueError):
            check_manifest(Path("Cargo.toml"), manifest)

    def test_repository(self):
        files = (
            subprocess.check_output(
                [
                    "git",
                    "ls-files",
                    "-z",
                    "--cached",
                    "--others",
                    "--exclude-standard",
                    "--",
                    "*.rs",
                    "*Cargo.toml",
                ]
            )
            .decode()
            .split("\0")
        )
        for name in filter(None, files):
            path = Path(name)
            if not path.is_file():
                continue
            with self.subTest(path=name):
                source = path.read_text(encoding="utf-8")
                if path.name == "Cargo.toml":
                    check_manifest(path, tomllib.loads(source))
                elif path.suffix == ".rs":
                    check_source(path, source)


if __name__ == "__main__":
    unittest.main()
