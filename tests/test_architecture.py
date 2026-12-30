"""Guard Mille's scope and check Cargo edges even without a Rust use statement."""

import subprocess
import tomllib
import unittest
from pathlib import Path


def assign(layers, files):
    # Match exact files and recursive directories only. An empty Mille layer
    # alone does not fail --fail-on warning, even after a directory rename.
    owners = {}
    names = set()
    for layer in layers:
        if layer["name"] in names:
            raise ValueError(f"Duplicate layer name: {layer['name']}")
        names.add(layer["name"])
        matches = set()
        for path in layer["paths"]:
            if path.endswith("/**"):
                matches.update(f for f in files if f.startswith(path[:-2]))
            else:
                matches.update(f for f in files if f == path)
        if not matches:
            raise ValueError(f"Empty layer: {layer['name']}")
        for name in matches:
            if name in owners:
                raise ValueError(f"Overlapping layers: {name}")
            owners[name] = layer
    missing = set(files) - owners.keys()
    if missing:
        raise ValueError(f"Rust files without a layer: {sorted(missing)}")
    return owners


def check_dependencies(manifest, allowed):
    def names(key):
        return {
            dep.replace("-", "_")
            for table in [manifest, *manifest.get("target", {}).values()]
            for dep in table.get(key, {})
        }

    # A new direct dependency requires explicit review, including optional
    # features and platforms not built by the current CI runner.
    for section, key in (("src", "dependencies"), ("build.rs", "build-dependencies")):
        changed = allowed[section] ^ names(key)
        if changed:
            raise ValueError(f"Review {key} and external_allow: {sorted(changed)}")
    missing = names("dev-dependencies") - allowed["tests"]
    if missing:
        raise ValueError(f"Missing test dependencies: {sorted(missing)}")


class Architecture(unittest.TestCase):
    def test_missing_duplicate_and_empty_layers_fail(self):
        files = ["src/main.rs"]
        layer = {"name": "app", "paths": ["src/**"]}
        other = {"name": "duplicate", "paths": files}
        with self.assertRaisesRegex(ValueError, "src/main.rs"):
            assign([], files)
        with self.assertRaisesRegex(ValueError, "src/main.rs"):
            assign([layer, other], files)
        with self.assertRaisesRegex(ValueError, "app"):
            assign([layer], [])

    def test_layer_names_are_unique(self):
        with self.assertRaisesRegex(ValueError, "app"):
            assign(
                [{"name": "app", "paths": [name]} for name in ("a.rs", "b.rs")],
                ["a.rs", "b.rs"],
            )

    def test_target_and_dev_dependencies_are_separate(self):
        manifest = tomllib.loads("""
            [target.'cfg(windows)'.dependencies]
            same-file = "1"
            [dev-dependencies]
            test-only = "1"
        """)
        allowed = {"src": {"same_file"}, "tests": {"test_only"}, "build.rs": set()}
        check_dependencies(manifest, allowed)
        allowed["src"].add("test_only")
        with self.assertRaisesRegex(ValueError, "test_only"):
            check_dependencies(manifest, allowed)
        allowed["src"].clear()
        with self.assertRaisesRegex(ValueError, "same_file"):
            check_dependencies(manifest, allowed)

    def test_repository(self):
        layers = tomllib.loads(Path("mille.toml").read_text())["layers"]
        for layer in layers:
            self.assertEqual(layer["dependency_mode"], "opt-in", layer["name"])
            self.assertEqual(layer["external_mode"], "opt-in", layer["name"])
        listing = subprocess.check_output(
            [
                "git",
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
                "--",
                "*.rs",
            ]
        ).decode()
        files = [name for name in listing.split("\0") if name and Path(name).is_file()]
        owners = assign(layers, files)
        for path in Path("crates").glob("*/Cargo.toml"):
            with self.subTest(manifest=path):
                allowed = {"src": set(), "tests": set(), "build.rs": set()}
                for name, layer in owners.items():
                    if name.startswith(path.parent.as_posix() + "/"):
                        section = Path(name).parts[2]
                        if section == "examples":
                            section = "tests"
                        allowed[section].update(layer["external_allow"])
                manifest = tomllib.loads(path.read_text())
                # A binary can import its own library (e.g. pdf_compare).
                lib_name = manifest.get("lib", {}).get(
                    "name", manifest["package"]["name"]
                )
                allowed["src"].discard(lib_name.replace("-", "_"))
                check_dependencies(manifest, allowed)


if __name__ == "__main__":
    unittest.main()
