"""Check the desktop dependency policy, including feature-gated code."""

import tomllib
import unittest
from graphlib import TopologicalSorter
from pathlib import Path

GUI = Path("crates/scrinium-bib")
SRC = GUI / "src"
RUNTIME = Path("crates/reference-runtime")


class DesktopBoundaries(unittest.TestCase):
    def test_distribution_model_check_requires_explicit_local_files(self):
        tasks = tomllib.loads(Path("mise.toml").read_text())["tasks"]
        verify = tasks["library:verify-model"]["run"]
        self.assertNotIn("library:verify-model", tasks["library:check"]["depends"])
        for name in ("SCRINIUM_TEST_RTEN", "SCRINIUM_RTEN_CANDIDATE"):
            self.assertIn(name, verify)
        self.assertLess(verify.index("error make"), verify.index("cargo nextest"))
        self.assertIn("--no-tests fail", verify)
        self.assertIn("rten_candidate_round_trip", verify)
        self.assertIn(f"--manifest-path {RUNTIME}/Cargo.toml --lib", verify)

    def test_model_build_reaches_only_the_shared_domain(self):
        package = tomllib.loads((GUI / "Cargo.toml").read_text())
        self.assertEqual(package["lib"]["path"], "src/domain/mod.rs")
        self.assertEqual(
            {
                name
                for section in [package, *package["target"].values()]
                for name, dep in section.get("dependencies", {}).items()
                if not isinstance(dep, dict) or not dep.get("optional", False)
            },
            {"reference-domain"},
        )
        for module in ("form", "selection", "pagination", "picks"):
            self.assertTrue((SRC / "domain" / f"{module}.rs").is_file())

    def test_bylaw_checks_the_model_in_isolation_and_the_shipping_binary(self):
        for path, kinds in (
            ("bylaw.toml", ["library"]),
            ("bylaw-desktop.toml", ["library", "binary"]),
        ):
            config = tomllib.loads(Path(path).read_text())
            self.assertEqual(
                config["analysis"]["manifest_path"], str(GUI / "Cargo.toml")
            )
            self.assertEqual(config["analysis"]["target_kinds"], kinds)
            self.assertIn("no-cycles", {rule["kind"] for rule in config["rule"]})
            self.assertEqual(config["analysis"]["incomplete"], "deny")
            self.assertEqual(
                config["selectors"]["model"]["modules"], ["scrinium_model::**"]
            )
            rule = next(
                rule for rule in config["rule"] if rule["kind"] == "only-dependencies"
            )
            self.assertEqual(rule["from"], "model")
            self.assertEqual(rule["allowed"], ["model", "domain"])
            self.assertFalse(rule["allow_self"])
            if kinds == ["library"]:
                self.assertTrue(config["analysis"]["no_default_features"])
            else:
                self.assertIn("library", config["analysis"]["features"])

    def test_bylaw_checks_config_and_services_in_their_own_library(self):
        config = tomllib.loads(Path("bylaw-runtime.toml").read_text())
        self.assertEqual(
            config["analysis"]["manifest_path"], str(RUNTIME / "Cargo.toml")
        )
        self.assertEqual(config["analysis"]["target_kinds"], ["library"])
        self.assertEqual(config["analysis"]["incomplete"], "deny")
        self.assertIn("no-cycles", {rule["kind"] for rule in config["rule"]})
        for layer in ("services", "config", "contracts", "policy"):
            self.assertIn(
                f"reference_runtime::{layer}::**", config["selectors"][layer]["modules"]
            )
        self.assertTrue(
            any(
                rule["kind"] == "forbid-dependencies"
                and rule.get("from") == "config"
                and "storage" in rule["to"]
                for rule in config["rule"]
            )
        )

    def test_mille_layer_directions(self):
        def checked_layers(crate):
            layers = {
                layer["name"]: layer
                for layer in tomllib.loads((crate / "mille.toml").read_text())["layers"]
            }
            # Include paths that are not compiled on the CI host.
            for name, layer in layers.items():
                self.assertLessEqual(set(layer["allow"]), layers.keys(), name)
            order = list(
                TopologicalSorter(
                    {n: layer["allow"] for n, layer in layers.items()}
                ).static_order()
            )
            self.assertEqual(len(order), len(layers))
            return layers

        layers = checked_layers(GUI)
        runtime = checked_layers(RUNTIME)
        self.assertEqual(
            layers["desktop-domain"]["external_allow"], ["reference_domain"]
        )
        self.assertEqual(layers["desktop-domain"]["allow"], [])
        self.assertLessEqual(
            {
                f"desktop-{name}"
                for name in (
                    "contracts",
                    "policy",
                    "config",
                    "services",
                    "worker",
                    "operations",
                    "committed",
                    "renderer",
                    "publishing",
                    "batch",
                    "papers",
                    "snapshot",
                    "samples",
                    "pages",
                    "documents",
                    "i18n",
                    "child",
                    "backup",
                    "import",
                    "semantic",
                    "research-service",
                )
            },
            runtime.keys(),
        )
        for layer in runtime.values():
            self.assertNotIn("desktop-ui", layer["allow"])
            self.assertFalse(
                set(layer["external_allow"])
                & {"gpui", "gpui_kit", "gpui_platform", "scrinium_bib"}
            )
        for name in ("contracts", "policy"):
            layer = runtime[f"desktop-{name}"]
            self.assertLessEqual(set(layer["allow"]), {"desktop-contracts"})
            allowed = {"serde", "reference_domain", "reference_application"}
            if name == "contracts":
                allowed.add("reference_services")
            self.assertLessEqual(set(layer["external_allow"]), allowed)

        self.assertFalse(
            set(layers["desktop-ui"]["external_allow"])
            & {"reference_storage", "reqwest"}
        )
        for name in ("desktop-dock", "desktop-window"):
            self.assertNotIn("desktop-ui", layers[name]["allow"])

    def test_desktop_accesses_external_storage_and_http_only_through_services(self):
        policy = tomllib.loads(Path("bylaw-desktop.toml").read_text())
        targets = next(
            r["to"] for r in policy["rule"] if r["id"] == "all-screens-use-services"
        )
        self.assertTrue({"network", "storage"}.issubset(targets))
        self.assertIn("reqwest", policy["selectors"]["network"]["external_crates"])

    def test_manuscript_repair_does_not_scan_files_in_gpui(self):
        view = (SRC / "ui/projects/repair.rs").read_text()
        for blocked in (
            "scan::check_project",
            "store::fingerprint",
            "Draft::preview_with",
            ".targets.insert(",
        ):
            self.assertNotIn(blocked, view)

    def test_post_commit_work_survives_the_view(self):
        for source in (SRC / "ui").rglob("*.rs"):
            code = source.read_text().split("#[cfg(test)]\nmod tests")[0]
            for effect in (
                "paper_changed(",
                "attachment_changed(",
                "run_with_index(",
                "Change::Import(",
                "Change::Attachment(",
                "Change::Paper(",
            ):
                self.assertNotIn(effect, code, source)

    def test_full_qa_runs_architecture_once_and_keeps_commit_checks_light(self):
        tasks = tomllib.loads(Path("mise.toml").read_text())["tasks"]
        self.assertIn("architecture:check", tasks["QA-full"]["depends"])
        self.assertEqual(tasks["QA-full"]["alias"], "QA-ci")
        for name in ("QA", "lint"):
            self.assertNotIn("architecture:check", tasks[name]["depends"])
        self.assertIn("lint:architecture", tasks["architecture:check"]["depends"])
        self.assertIn("--test architecture", " ".join(tasks["library:check"]["run"]))
        workflow = Path(".github/workflows/build.yml").read_text()
        self.assertEqual(workflow.count("mise run QA-full"), 1)
        self.assertNotIn("mise run architecture:check", workflow)
        self.assertNotIn("cargo bylaw check", workflow)

    def test_architecture_tool_is_provided_by_the_desktop_flake(self):
        task = tomllib.loads(Path("mise.toml").read_text())["tasks"][
            "architecture:check"
        ]
        self.assertEqual(
            task["run"], "nu --no-config-file scripts/check-architecture.nu"
        )
        script = Path("scripts/check-architecture.nu").read_text()
        self.assertIn("exec ./scripts/dev.nu desktop -c", script)
        for path in ("bylaw.toml", "bylaw-desktop.toml", "bylaw-runtime.toml"):
            self.assertEqual(script.count(f"cargo bylaw check --config {path}"), 1)
        flake = Path("flake.nix").read_text()
        self.assertIn("nix/cargo-bylaw.nix", flake)
        self.assertIn("cargoBylaw", flake.split("desktop = pkgs.mkShell")[1])
        self.assertNotIn(
            "cargoBylaw",
            flake.split("cross = pkgs.mkShell")[1].split("desktop = pkgs.mkShell")[0],
        )
        self.assertIn("nix/*.nix", Path("scripts/dev.nu").read_text())
        self.assertNotIn(
            "target/architecture", Path(".github/actions/setup/action.yml").read_text()
        )

    def test_gui_is_the_main_binary(self):
        package = tomllib.loads((GUI / "Cargo.toml").read_text())
        targets = {b["name"]: b["path"] for b in package["bin"]}
        self.assertEqual(targets["scrinium-bib"], "src/main.rs")
        self.assertEqual(
            targets["scrinium-gpui-probe"], "src/bin/scrinium-gpui-probe.rs"
        )

    def test_project_writes_are_owned_by_headless_services(self):
        registry = RUNTIME / "src/services/publishing.rs"
        projects = registry.with_suffix("") / "projects.rs"
        self.assertIn(
            "struct Registry", (projects.parent / "destination.rs").read_text()
        )
        self.assertIn("fn publish_with(", projects.read_text())
        for module in ("events", "panel"):
            self.assertTrue((SRC / "ui/styles/updates" / f"{module}.rs").is_file())

    def test_library_waits_for_both_workers_before_quitting(self):
        view = (SRC / "ui/mod.rs").read_text()
        self.assertIn("this.style_session.refresh.take()", view)
        self.assertNotIn("worker.shutdown()", view)
        self.assertLess(view.index("close_library("), view.index("drained.await"))
        self.assertLess(
            view.index("drained.await"),
            view.index("cx.quit()", view.index("drained.await")),
        )
        self.assertIn(
            "style_session.refresh = Some(updates)",
            (SRC / "ui/styles/updates/events.rs").read_text(),
        )

    def test_bibliography_screen_cannot_own_the_refresh_loop(self):
        events = (SRC / "ui/styles/updates/events.rs").read_text()
        self.assertIn("AutoRefresh::start", events)
        for pattern in ("changes::subscribe", "Duration::", ".take()", "registry.run("):
            self.assertNotIn(pattern, events)

    def test_ownership_of_rendering_and_citation(self):
        theme = (SRC / "widgets/theme.rs").read_text()
        self.assertIn("const ACCENT:", theme)
        self.assertNotIn("view::", theme)
        naming = (SRC / "ui/naming.rs").read_text()
        self.assertNotIn("table::", naming)
        self.assertNotIn("fn copy_text(", naming)
        quarto = (RUNTIME / "src/services/operations/formatting/quarto.rs").read_text()
        self.assertIn("pub fn copy_text(", quarto)
        self.assertIn("quarto::citation(", quarto)
        for path in (SRC / "ui").rglob("*.rs"):
            with self.subTest(path=path):
                source = path.read_text()
                self.assertNotIn("quarto::citation(", source)
                self.assertNotIn("reference_word_docx::", source)
                self.assertNotIn("reference_import::", source)


if __name__ == "__main__":
    unittest.main()
