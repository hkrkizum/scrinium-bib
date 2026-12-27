"""Additional source guards for cfg-gated code. Rustc and Clippy enforce the lints."""

import re
from pathlib import Path

FFI = Path("crates/reference-word-ffi")
FORBIDDEN = ("expect_used", "panic", "unreachable", "unwrap_used")


def check_manifest(path, manifest):
    boundary = path == FFI / "Cargo.toml"
    if path == Path("Cargo.toml"):
        manifest = manifest["workspace"]
    lints = manifest.get("lints", {})
    if lints.get("workspace") and not boundary:
        return
    rust = {"unsafe_code": "deny" if boundary else "forbid"}
    clippy = dict.fromkeys(FORBIDDEN, "forbid")
    if boundary:
        rust["unsafe_op_in_unsafe_fn"] = "deny"
        clippy.update(undocumented_unsafe_blocks="deny", missing_safety_doc="deny")
    for group, rules in (("rust", rust), ("clippy", clippy)):
        for lint, level in rules.items():
            if lints.get(group, {}).get(lint) != level:
                raise ValueError(f"{path}: {group}.{lint} must be {level}")


def check_source(path, source):
    if path == FFI / "src/lib.rs":
        source = source.replace("#[allow(unsafe_code)]\nmod abi;", "", 1)
    if re.search(
        r"\b(?:allow|warn|expect)\s*\([^)]*\b(?:unsafe_code|unsafe_op_in_unsafe_fn|"
        r"undocumented_unsafe_blocks|missing_safety_doc)\b",
        source,
    ):
        raise ValueError(f"{path}: do not relax FFI lints")
    if path.is_relative_to(FFI / "src/abi"):
        if re.search(r"\bunsafe\s+impl\b[^{;]*\b(?:Send|Sync)\b", source):
            raise ValueError(f"{path}: COM interfaces must stay on their apartment")
    elif re.search(r"\bunsafe\s*(?:[{(]|\b(?:fn|impl|trait|extern)\b)", source):
        raise ValueError(f"{path}: unsafe is restricted to the Word ABI")
