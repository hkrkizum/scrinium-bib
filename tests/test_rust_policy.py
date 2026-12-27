"""Exercise the FFI exception and enforce it on repository-owned Rust."""

import subprocess
import tomllib
import unittest
from pathlib import Path

from rust_policy import check_manifest, check_source

FFI = Path("crates/reference-word-ffi")


class RustPolicy(unittest.TestCase):
    def test_ffi_exemption_is_local(self):
        exception = "#[allow(unsafe_code)]\nmod abi;"
        check_source(FFI / "src/lib.rs", exception)
        check_source(FFI / "src/abi/call.rs", "unsafe { invoke() }")
        for path, source in [
            (FFI / "src/lib.rs", exception + "\nunsafe { invoke() }"),
            (FFI / "src/logic.rs", "#![allow(unsafe_code)]"),
            (FFI / "src/abi/object.rs", "unsafe impl Sync for Object {}"),
            (FFI / "src/abi/object.rs", "#[allow(clippy::undocumented_unsafe_blocks)]"),
            (FFI / "src/bin/probe.rs", "#[cfg_attr(windows, allow(unsafe_code))]"),
            (Path("crates/reference-domain/src/lib.rs"), exception),
        ]:
            with self.subTest(path=path), self.assertRaises(ValueError):
                check_source(path, source)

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
