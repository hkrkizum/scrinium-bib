"""Guard Mille's scope and check Cargo edges even without a Rust use statement."""

import subprocess
import tomllib
import unittest
from graphlib import TopologicalSorter
from pathlib import Path
from unittest.mock import patch

from architecture import bylaw_config, check_modules, check_workspace, workspaces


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

    def test_every_crate_has_an_acyclic_internal_policy(self):
        workspace = tomllib.loads(Path("mille.toml").read_text())["layers"]
        crates = {
            Path(layer["paths"][0]).parents[1].name.replace("-", "_"): layer["name"]
            for layer in workspace
            if layer["paths"][0].endswith("/src/**")
        }
        domain = next(layer for layer in workspace if layer["name"] == "domain")
        self.assertEqual(domain["allow"], [])
        self.assertEqual(domain["external_allow"], [])
        for manifest in Path("crates").glob("*/Cargo.toml"):
            directory = manifest.parent
            with self.subTest(crate=directory):
                layers = tomllib.loads((directory / "mille.toml").read_text())["layers"]
                owners = assign(
                    layers,
                    [
                        p.relative_to(directory).as_posix()
                        for p in (directory / "src").rglob("*.rs")
                    ],
                )
                outer = next(
                    layer
                    for layer in workspace
                    if f"{directory.as_posix()}/src/**" in layer["paths"]
                )
                self.assertGreater(len({layer["name"] for layer in owners.values()}), 1)
                self.assertEqual(
                    {crates[dep] for dep in outer["external_allow"] if dep in crates}
                    - {outer["name"]},
                    set(outer["allow"]),
                )
                for layer in layers:
                    self.assertEqual(layer["dependency_mode"], "opt-in")
                    self.assertEqual(layer["external_mode"], "opt-in")
                self.assertEqual(
                    {dep for layer in layers for dep in layer["external_allow"]},
                    set(outer["external_allow"]),
                )
                dependencies = {layer["name"]: layer["allow"] for layer in layers}
                self.assertEqual(
                    set(TopologicalSorter(dependencies).static_order()),
                    set(dependencies),
                )

    def test_bylaw_rejects_even_a_cycle_within_one_mille_layer(self):
        def edge(origin, target, *evidence):
            return {
                "origin": {"id": f"test::sample::{origin}"},
                "target": {"id": f"test::sample::{target}"},
                "evidence": [{"kind": k, "description": d} for k, d in evidence],
            }

        down = edge("parser", "parser::item", ("call", "item::read"))
        up = edge(
            "parser::item", "parser", ("re-export", "super::Item"), ("path", "super")
        )
        self.assertEqual(check_modules("sample", [down, up], {"parser": []}), 1)
        up["evidence"].append({"kind": "path", "description": "super::Context"})
        with self.assertRaisesRegex(ValueError, "cycle.*parser"):
            check_modules("sample", [down, up], {"parser": []})
        with self.assertRaisesRegex(ValueError, "parser -> io"):
            check_modules(
                "sample",
                [edge("parser", "io", ("call", "read"))],
                {"parser": [], "io": []},
            )
        with self.assertRaisesRegex(ValueError, "No module edges"):
            check_modules("sample", [], {})

    def test_failed_analysis_is_not_parsed_as_a_report(self):
        failure = subprocess.CompletedProcess(["cargo", "bylaw"], 1, stdout=b"")
        with (
            patch("architecture.subprocess.run", return_value=failure),
            self.assertRaises(subprocess.CalledProcessError),
        ):
            check_workspace(Path("Cargo.toml"), ["reference-domain"])

    def test_desktop_bylaw_keeps_research_boundaries_in_the_binary(self):
        config = tomllib.loads(Path("bylaw-desktop.toml").read_text())
        self.assertIn("binary", config["analysis"]["target_kinds"])
        selectors = config["selectors"]
        root = "scrinium_bib::ui::research"
        self.assertEqual(selectors["research"]["modules"], [f"{root}::**"])
        self.assertIn("reference_storage", selectors["storage"]["external_crates"])
        rules = {rule["id"]: rule for rule in config["rule"]}
        storage = rules["research-delegates-persistence"]
        self.assertEqual(storage["kind"], "forbid-dependencies")
        self.assertEqual(storage["from"], "research")
        self.assertIn("storage", storage["to"])
        views = rules["research-presentations-acyclic"]
        self.assertEqual(views["kind"], "no-cycles")
        self.assertEqual(views["grouping"], "slices")
        slices = {item["selector"] for item in views["slices"]}
        for name in ("grid", "gallery", "explore"):
            self.assertIn(name, slices)
            self.assertIn(name, views["within"])
            self.assertEqual(selectors[name]["modules"], [f"{root}::{name}::**"])

    def test_bylaw_covers_all_headless_manifests(self):
        expected = {p.parent.name for p in Path("crates").glob("*/Cargo.toml")} - {
            "scrinium-bib",
            "reference-runtime",
        }
        config = tomllib.loads(Path("bylaw-runtime.toml").read_text())
        self.assertEqual(config["analysis"]["packages"], ["reference-runtime"])
        self.assertIn(
            "bylaw-runtime.toml", Path("scripts/check-architecture.nu").read_text()
        )
        seen = []
        for manifest, names in workspaces():
            config = tomllib.loads(bylaw_config(manifest, names))
            self.assertEqual(config["analysis"]["incomplete"], "deny")
            self.assertEqual(set(config["selectors"]), set(names))
            for name in names:
                self.assertIn(f"{name}-edges", {r["id"] for r in config["rule"]})
            seen.extend(names)
        self.assertCountEqual(seen, expected)
        self.assertIn(
            "python3 -B tests/architecture.py bylaw",
            Path("scripts/check-architecture.nu").read_text(),
        )
        tasks = tomllib.loads(Path("mise.toml").read_text())["tasks"]
        self.assertEqual(
            tasks["lint:architecture"]["run"], "python3 -B tests/architecture.py mille"
        )

    def test_repository(self):
        layers = tomllib.loads(Path("mille.toml").read_text())["layers"]
        dependencies = {layer["name"]: layer["allow"] for layer in layers}
        self.assertEqual(
            set(TopologicalSorter(dependencies).static_order()), set(dependencies)
        )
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


class HeadlessServices(unittest.TestCase):
    def test_every_runtime_service_is_checked_for_cycles(self):
        config = tomllib.loads(Path("bylaw-runtime.toml").read_text())
        services = Path("crates/reference-runtime/src/services")
        expected = {
            "reference_runtime::services::" + file.stem + "::**"
            for file in services.glob("*.rs")
            if file.stem != "mod"
        }
        rule = next(r for r in config["rule"] if r["id"] == "service-cycles")
        self.assertEqual(rule["kind"], "no-cycles")
        self.assertEqual(rule["scope"], "actual")
        checked = {s["selector"] for s in rule["slices"]}
        self.assertEqual(set(rule["within"]), checked)
        self.assertEqual(
            expected,
            {
                module
                for key in checked
                for module in config["selectors"][key]["modules"]
            },
        )

    def test_ports_only_and_no_private_desktop_services(self):
        def deps(name):
            package = tomllib.loads(Path(f"crates/{name}/Cargo.toml").read_text())
            return {
                spec.get("package", key) if isinstance(spec, dict) else key
                for section in [package, *package.get("target", {}).values()]
                for key, spec in section.get("dependencies", {}).items()
            }

        pending = ["reference-runtime", "reference-services"]
        visited = set()
        while pending:
            name = pending.pop()
            if name in visited:
                continue
            visited.add(name)
            direct = deps(name)
            self.assertFalse(
                {"gpui", "gpui_platform", "gpui-kit", "scrinium-bib"} & direct, name
            )
            pending.extend(
                dep for dep in direct if (Path("crates") / dep / "Cargo.toml").exists()
            )

        self.assertFalse(Path("crates/scrinium-bib/src/services").exists())
        self.assertIn("reference-services", deps("reference-cli"))
        self.assertIn("reference-runtime", deps("scrinium-bib"))
        self.assertIn("reference-services", deps("reference-runtime"))
        self.assertFalse(
            {"gpui", "gpui-kit", "scrinium-bib"} & deps("reference-runtime")
        )
        self.assertFalse(
            {
                "reference-storage",
                "reqwest",
                "reference-inference",
                "reference-word-docx",
                "reference-import",
            }
            & deps("scrinium-bib")
        )
        self.assertNotIn("reference-import", deps("reference-storage"))
        self.assertLessEqual(
            deps("reference-services"),
            {
                "reference-application",
                "reference-domain",
                "reference-word",
                "serde",
                "thiserror",
            },
        )


if __name__ == "__main__":
    unittest.main()
