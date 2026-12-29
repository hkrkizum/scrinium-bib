"""Additional source guards for cfg-gated code. Rustc and Clippy enforce the lints."""

import re
from pathlib import Path

FORBIDDEN = ("expect_used", "panic", "unreachable", "unwrap_used")


def check_manifest(path, manifest):
    if path == Path("Cargo.toml"):
        manifest = manifest["workspace"]
    lints = manifest.get("lints", {})
    if lints.get("workspace"):
        return
    rust = {"unsafe_code": "forbid"}
    clippy = dict.fromkeys(FORBIDDEN, "forbid")
    for group, rules in (("rust", rust), ("clippy", clippy)):
        for lint, level in rules.items():
            if lints.get(group, {}).get(lint) != level:
                raise ValueError(f"{path}: {group}.{lint} must be {level}")


def check_source(path, source):
    if re.search(
        r"\b(?:allow|warn|expect)\s*\([^)]*\b(?:unsafe_code|unsafe_op_in_unsafe_fn|"
        r"undocumented_unsafe_blocks|missing_safety_doc)\b",
        source,
    ):
        raise ValueError(f"{path}: do not relax safety lints")
    if re.search(r"\bunsafe\s*(?:[{(]|\b(?:fn|impl|trait|extern)\b)", source):
        raise ValueError(f"{path}: unsafe is forbidden")
