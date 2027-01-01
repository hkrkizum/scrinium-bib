"""Check or synchronize Scrinium's release number without resolving dependencies."""

import argparse
import re
import shutil
import sys
import tomllib
from pathlib import Path
from tempfile import NamedTemporaryFile

# Tags support prereleases. Build metadata is unsupported by the installer.
NUMBER = r"(?:0|[1-9][0-9]*)"
IDENTIFIER = rf"(?:{NUMBER}|[0-9]*[A-Za-z-][0-9A-Za-z-]*)"
VERSION = re.compile(
    rf"{NUMBER}\.{NUMBER}\.{NUMBER}(?:-{IDENTIFIER}(?:\.{IDENTIFIER})*)?"
)
APPLICATIONS = (
    "scrinium-bib",
    "reference-pdf",
    "reference-runtime",
    "reference-inference",
)
COMPARISONS = ("docx-compare", "pdf-compare", "inference-compare")


def read(path):
    if path.is_symlink():
        raise ValueError(f"Refusing to update symlink {path}")
    return path.read_bytes().decode("utf-8")


def replace_version(text, old, new):
    # Keep comments, whitespace and CRLF, even when a dependency uses the same number.
    return re.sub(
        rf"""(?m)^([ \t]*version[ \t]*=[ \t]*['"]){re.escape(old)}(?=['"])""",
        rf"\g<1>{new}",
        text,
        count=1,
    )


def check_paths(path, manifest):
    for table in [manifest, *manifest.get("target", {}).values()]:
        for key in ("dependencies", "dev-dependencies", "build-dependencies"):
            for name, spec in table.get(key, {}).items():
                if not isinstance(spec, dict) or "path" not in spec:
                    continue
                directory = (path.parent / spec["path"]).resolve()
                if (
                    directory.parent != Path("crates").resolve()
                    or not (directory / "Cargo.toml").is_file()
                ):
                    raise ValueError(f"{path}: expected a local crate for {name}")
                if "version" in spec:
                    raise ValueError(
                        f"{path}: omit the version for path dependency {name}"
                    )


def lock_versions(path, versions, required):
    text = read(path)
    packages = tomllib.loads(text)["package"]
    blocks = text.split("[[package]]")
    found = set()
    for index, (block, package) in enumerate(zip(blocks[1:], packages, strict=True), 1):
        if "source" in package:
            continue
        name = package["name"]
        if name not in versions or name in found:
            raise ValueError(f"{path}: unexpected local package {name}")
        found.add(name)
        required.update(versions.keys() & set(package.get("dependencies", ())))
        if package["version"] != versions[name]:
            blocks[index] = replace_version(block, package["version"], versions[name])
            if blocks[index] == block:
                raise ValueError(f"{path}: cannot update {name}")
    if required - found:
        raise ValueError(f"{path}: missing local packages {sorted(required - found)}")
    return text, "[[package]]".join(blocks)


def manifest_version(path, section, version):
    text = read(path)

    def value(content):
        doc = tomllib.loads(content)
        return (doc["workspace"] if section == "[workspace.package]" else doc)[
            "package"
        ]["version"]

    previous = value(text)
    if previous == version:
        return text, text
    prefix, header, body = text.partition(section)
    updated = prefix + header + replace_version(body, previous, version)
    if value(updated) != version:
        raise ValueError(f"{path}: cannot update {section}.version")
    return text, updated


def plan(target):
    top = Path("Cargo.toml")
    workspace = tomllib.loads(read(top))["workspace"]
    check_paths(top, workspace)
    current = workspace["package"]["version"]
    version = target if target is not None else current
    if not VERSION.fullmatch(version):
        raise ValueError(f"Expected X.Y.Z or X.Y.Z-prerelease, got {version!r}")
    # Project receipts cap identifiers at 128 bytes. Windows VERSIONINFO
    # stores the three numeric release components in 16-bit words.
    if len(version) > 128 or any(
        int(part) > 65535 for part in version.partition("-")[0].split(".")
    ):
        raise ValueError("Version exceeds the project receipt or Windows PE limit")
    registered = set(workspace["members"]) | {
        f"crates/{name}" for name in APPLICATIONS + COMPARISONS
    }
    extra = {
        p.parent.as_posix() for p in Path("crates").glob("*/Cargo.toml")
    } - registered
    if extra:
        raise ValueError(f"Unregistered packages: {sorted(extra)}")
    versions = {}
    for member in workspace["members"]:
        path = Path(member) / "Cargo.toml"
        manifest = tomllib.loads(read(path))
        check_paths(path, manifest)
        package = manifest["package"]
        if package["version"] != {"workspace": True}:
            raise ValueError(f"{path}: use version.workspace = true")
        versions[package["name"]] = version

    locks = {Path("Cargo.lock"): set(versions)}
    changes = {}
    mirrors = {top: "[workspace.package]", Path("dist-workspace.toml"): "[package]"}
    for directory in APPLICATIONS + COMPARISONS:
        path = Path("crates") / directory / "Cargo.toml"
        manifest = tomllib.loads(read(path))
        check_paths(path, manifest)
        package = manifest["package"]
        if directory in APPLICATIONS:
            mirrors[path] = "[package]"
            versions[package["name"]] = version
        else:
            if package["version"] != "0.0.0":
                raise ValueError(f"{path}: comparison tools must remain at 0.0.0")
            versions[package["name"]] = "0.0.0"
        locks[path.with_name("Cargo.lock")] = {package["name"]}

    for path, section in mirrors.items():
        original, updated = manifest_version(path, section, version)
        if original != updated:
            changes[path] = (original, updated)
    for path, required in locks.items():
        original, updated = lock_versions(path, versions, required)
        if original != updated:
            changes[path] = (original, updated)
    return version, changes


def replace(path, content):
    with NamedTemporaryFile(dir=path.parent, delete=False) as output:
        tmp = Path(output.name)
    try:
        tmp.write_bytes(content.encode("utf-8"))
        shutil.copymode(path, tmp)
        tmp.replace(path)
    finally:
        tmp.unlink(missing_ok=True)


def apply(changes):
    written = {}
    try:
        for path, (before, after) in changes.items():
            if read(path) != before:
                raise ValueError(f"{path} changed during the update")
            replace(path, after)
            written[path] = before
    except (OSError, ValueError, KeyboardInterrupt):
        for path, original in written.items():
            replace(path, original)
        raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("check").set_defaults(version=None)
    commands.add_parser("bump").add_argument("version")
    args = parser.parse_args()
    try:
        version, changes = plan(args.version)
        if args.command == "check" and changes:
            raise ValueError(f"Expected {version} in " + ", ".join(map(str, changes)))
        apply(changes)
    except (OSError, ValueError, TypeError, KeyError) as error:
        sys.exit(f"Release version check failed: {error}")
    print(version)


if __name__ == "__main__":
    main()
