"""Enforce safe Rust throughout repository-owned code."""

import hashlib
import subprocess
import tomllib
import unittest
from pathlib import Path

from rust_policy import check_manifest, check_source

FFI = Path("crates/reference-word-ffi")


# This registry dependency is temporarily vendored for RUSTSEC-2026-0724.
# Only the reviewed manifest and byte-identical upstream files below are
# external. All three backported files and every new source use check_source.
EXTERNAL_ZBUS = {
    "third_party/zbus/Cargo.toml": "a2701ec942429ba66288be9e6220239a0d4cd1f3dcd859ffb2ce4f76d394d892",
    "third_party/zbus/src/address/mod.rs": "14bfbfa71f7b17f7340d891ced5f4535bd2ef01b156f296df1da1f751b69536d",
    "third_party/zbus/src/address/transport/mod.rs": "40cad45313e7630d40180245b4fbc545695589b8df8c0232717503d6baa8db53",
    "third_party/zbus/src/connection/socket/unix.rs": "eea690019fb8b735bfdb05e8914276fd81414d7ca6cb79a088d47fdb1c75732b",
    "third_party/zbus/src/fdo/peer.rs": "ef20cbbc68ba97d8e616947e5bb1dc44964134d9aa35eaf7d45a7ecfcf771e92",
    "third_party/zbus/src/message/builder.rs": "3f39c1b29643fad69200f79bb968cb77a68fa5fcbd2dd5dbdf64b665d98719ae",
    "third_party/zbus/src/message/mod.rs": "41c8561681fb28898aef4c3273f619ad6fd81c720edc7f9515b6f9d26ad8545f",
    "third_party/zbus/src/object_server/interface/mod.rs": "c552c15a9b809cf02c94e9a39c3e19ee919dea1e670965edc30b7a194c8c11f5",
    "third_party/zbus/src/win32.rs": "554951caeaf3b9463f6c47e59f06cc2e07b964791a028e49686f187e5b984ca6",
}


class RustPolicy(unittest.TestCase):
    def test_external_zbus_is_pinned(self):
        for name, digest in EXTERNAL_ZBUS.items():
            with self.subTest(path=name):
                self.assertEqual(
                    hashlib.sha256(Path(name).read_bytes()).hexdigest(), digest
                )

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
        desktop = tomllib.loads(Path("tools/gpui-probe/Cargo.toml").read_text())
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
            if name in EXTERNAL_ZBUS:
                continue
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
