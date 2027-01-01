//! Enforce each crate's local Mille rules, including code disabled by cfg.
use serde::Deserialize;
use std::{collections::BTreeSet, error::Error, fs, path::Path};
use syn::{
    UseTree,
    ext::IdentExt,
    visit::{self, Visit},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[test]
fn local_rules_check_modules_even_in_inactive_and_inline_code() -> Result<()> {
    let mut rules: Rules = toml::from_str(
        r#"
        [[layers]]
        name = "entry"
        paths = ["src/lib.rs", "src/engine/mod.rs"]
        allow = []
        external_allow = ["driver"]

        [[layers]]
        name = "parser"
        paths = ["src/parser.rs", "src/parser/**"]
        allow = []
        external_allow = []

        [[layers]]
        name = "writer"
        paths = ["src/engine/writer.rs"]
        allow = ["parser"]
        external_allow = []
        "#,
    )?;
    rules.files.extend(
        [
            "lib",
            "engine/mod",
            "engine/writer",
            "parser",
            "parser/tree",
        ]
        .map(String::from),
    );
    for (origin, source, edge) in [
        ("lib", "use self::parser::Node;", "entry -> parser"),
        (
            "lib",
            "fn save() { engine::writer::save(); }",
            "entry -> writer",
        ),
        (
            "engine/mod",
            "use writer::{self as out, Save};",
            "entry -> writer",
        ),
        (
            "parser/tree",
            "#[cfg(any())] use crate::{parser::Node, engine::{writer::Save as S}};",
            "parser -> writer",
        ),
        (
            "parser",
            "mod tests { fn save() { super::super::engine::writer::save(); } }",
            "parser -> writer",
        ),
        (
            "parser",
            "type Out = <crate::engine::writer::Save as Clone>::Output;",
            "parser -> writer",
        ),
        (
            "parser",
            "pub use crate::r#engine::r#writer::*;",
            "parser -> writer",
        ),
        (
            "parser",
            "#[cfg(windows)] fn save() { driver::save(); }",
            "parser -> driver",
        ),
    ] {
        let errors = rules.check(origin, source)?;
        assert!(
            errors.iter().any(|e| e.contains(edge)),
            "{origin}: {source}: {errors:?}"
        );
    }
    for (origin, source) in [
        ("parser", "use crate::PublicType;"),
        ("engine/writer", "pub(super) fn save() {}"),
        ("engine/writer", "pub(in crate::engine) fn save() {}"),
        ("engine/writer", "use super::super::parser::Node;"),
    ] {
        assert!(
            rules.check(origin, source)?.is_empty(),
            "{origin}: {source}"
        );
    }
    Ok(())
}

#[test]
fn actual_mille_rules_reject_reverse_edges() -> Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let rules = Rules::load(dir)?;
    for (origin, source) in [
        ("domain/form", "use reference_storage::SqliteStore;"),
        ("domain/form", "fn call() { crate::ui::start(); }"),
        ("domain/form", "use reference_runtime::services;"),
        ("ui/research/dashboard/groups", "use gpui::Context;"),
        (
            "widgets/theme",
            "fn theme() { let _ = crate::ui::view::ACCENT; }",
        ),
    ] {
        assert!(
            !rules.check(origin, source)?.is_empty(),
            "{origin}: {source}"
        );
    }
    let rules = Rules::load(&dir.join("../reference-services"))?;
    for (module, dependency) in [
        ("contracts/search", "reference_storage"),
        ("catalog", "reference_runtime"),
        ("publication", "gpui"),
        ("attachments", "reference_pdf"),
        ("review", "reqwest"),
    ] {
        assert!(
            !rules
                .check(module, &format!("use {dependency}::Item;"))?
                .is_empty()
        );
    }
    let rules = Rules::load(&dir.join("../reference-runtime"))?;
    for (origin, source) in [
        (
            "policy/order",
            "use super::super::services::worker as worker;",
        ),
        ("policy/mod", "fn run() { gpui::app(); }"),
        ("services/worker", "pub use gpui::*;"),
        ("services/research/commands", "use gpui::Context;"),
        (
            "contracts/research",
            "use crate::services::research::snapshot;",
        ),
        ("services/mod", "use reference_storage::SqliteStore;"),
        ("services/word_pages", "use super::word_documents::Output;"),
        ("config/mod", "#[cfg(windows)] use gpui::App;"),
        ("config/validation", "use reference_storage::SqliteStore;"),
    ] {
        assert!(
            !rules.check(origin, source)?.is_empty(),
            "{origin}: {source}"
        );
    }
    assert!(
        rules
            .check("policy/order", "use crate::contracts::SearchField;")?
            .is_empty()
    );
    Ok(())
}

#[test]
fn local_mille_rules_reject_reverse_edges_across_workspaces() -> Result<()> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("missing crates directory")?;
    for (name, module, source) in [
        (
            "reference-storage",
            "duplicates",
            "use crate::transfer::Action;",
        ),
        (
            "reference-storage",
            "attachments",
            "#[cfg(test)] use crate::transfer;",
        ),
        ("reference-storage", "advanced", "use super::search;"),
        ("reference-storage", "index", "use crate::migration;"),
        (
            "reference-citation",
            "engine",
            "use crate::{document::Site, layout};",
        ),
        ("reference-word-docx", "package", "use crate::odt;"),
        ("reference-word-docx", "scan", "use crate::draft::Draft;"),
        ("reference-pdf", "types", "use crate::raster;"),
        ("scrinium-e2e", "fixtures", "use crate::distribution;"),
        (
            "scrinium-e2e",
            "distribution/windows_ui",
            "use crate::pages;",
        ),
        (
            "scrinium-e2e",
            "distribution/windows_ui",
            "use rusqlite::Connection;",
        ),
    ] {
        let rules = Rules::load(&crates.join(name))?;
        assert!(
            !rules.check(module, source)?.is_empty(),
            "{name}/src/{module}: {source}"
        );
    }
    Ok(())
}

#[test]
fn all_desktop_rust_sources_follow_mille() -> Result<()> {
    let desktop = Path::new(env!("CARGO_MANIFEST_DIR"));
    let rules = Rules::load(desktop)?;
    let mut graph = BTreeSet::new();
    let problems = rules.inspect(desktop, &mut graph)?;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert_eq!(ui_cycle(graph), None);
    Ok(())
}

#[test]
fn all_other_crates_follow_their_local_mille_rules() -> Result<()> {
    let desktop = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut problems = Vec::new();
    for entry in fs::read_dir(desktop.parent().ok_or("missing crates directory")?)? {
        let dir = entry?.path();
        if dir == desktop || !dir.join("Cargo.toml").is_file() {
            continue;
        }
        let rules = Rules::load(&dir)?;
        problems.extend(rules.inspect(&dir, &mut BTreeSet::new())?);
    }
    problems.sort();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn reports_the_actual_cycle_even_with_unrelated_callers() -> Result<()> {
    let rules = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")))?;
    let mut graph = BTreeSet::new();
    for (module, source) in [
        ("ui/commands", "use super::{view, feedback::Toast};"),
        ("ui/view", "use crate::ui::styles::Manager;"),
        ("ui/styles", "fn run(){crate::ui::table::reset();}"),
    ] {
        rules.check_edges(module, source, &mut graph)?;
    }
    assert_eq!(ui_cycle(graph.clone()), None);
    rules.check_edges("ui/table", "use super::view::sort;", &mut graph)?;
    assert_eq!(
        ui_cycle(graph).as_deref(),
        Some("styles -> table -> view -> styles")
    );
    Ok(())
}

fn ui_cycle(mut graph: BTreeSet<(String, String)>) -> Option<String> {
    // Strip callers and leaves. Any remaining edge leads to a dependency cycle
    // between presentation features, even when no pair imports each other.
    loop {
        let outgoing: BTreeSet<_> = graph.iter().map(|(from, _)| from.clone()).collect();
        let incoming: BTreeSet<_> = graph.iter().map(|(_, to)| to.clone()).collect();
        let before = graph.len();
        graph.retain(|(from, to)| incoming.contains(from) && outgoing.contains(to));
        if graph.len() == before {
            break;
        }
    }
    let mut current = &graph.first()?.0;
    let mut path = Vec::new();
    loop {
        if let Some(start) = path.iter().position(|node| *node == current.as_str()) {
            path.push(current.as_str());
            return Some(path[start..].join(" -> "));
        }
        path.push(current.as_str());
        current = &graph.iter().find(|(from, _)| from == current)?.1;
    }
}

#[derive(Deserialize)]
struct Rules {
    layers: Vec<Layer>,
    #[serde(skip)]
    files: BTreeSet<String>,
}

#[derive(Deserialize)]
struct Layer {
    name: String,
    paths: Vec<String>,
    allow: Vec<String>,
    external_allow: Vec<String>,
}

impl Rules {
    fn load(dir: &Path) -> Result<Self> {
        let file = dir.join("mille.toml");
        let source = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let mut rules: Self = toml::from_str(&source)?;
        let root = dir.join("src");
        rules.collect_sources(&root, &root)?;
        Ok(rules)
    }

    fn collect_sources(&mut self, root: &Path, dir: &Path) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                self.collect_sources(root, &path)?;
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let module = path.strip_prefix(root)?.with_extension("");
                self.files
                    .insert(module.to_string_lossy().replace('\\', "/"));
            }
        }
        Ok(())
    }

    fn owner(&self, module: &str) -> Option<&Layer> {
        let file = format!("src/{module}.rs");
        self.layers.iter().find(|layer| {
            layer
                .paths
                .iter()
                .any(|pattern| match pattern.strip_suffix("**") {
                    Some(dir) => file.starts_with(dir),
                    None => *pattern == file,
                })
        })
    }

    // Match actual modules, not arbitrary suffixes accepted by a directory
    // glob. A root symbol can be a re-export from any layer. Leave resolving
    // those names to the semantic check instead of guessing lib.rs.
    fn target(&self, path: &[String], base: usize) -> Option<&Layer> {
        for depth in (base + 1..=path.len()).rev() {
            let module = path[..depth].join("/");
            for file in [&module, &format!("{module}/mod")] {
                if self.files.contains(file) {
                    return self.owner(file);
                }
            }
        }
        None
    }

    fn check(&self, module: &str, source: &str) -> Result<Vec<String>> {
        self.check_edges(module, source, &mut BTreeSet::new())
    }

    fn check_edges(
        &self,
        module: &str,
        source: &str,
        graph: &mut BTreeSet<(String, String)>,
    ) -> Result<Vec<String>> {
        let origin = self
            .owner(module)
            .ok_or_else(|| format!("No layer: {module}"))?;
        let mut paths = Paths::default();
        paths.visit_file(&syn::parse_file(source)?);
        let mut errors = Vec::new();
        let scope: Vec<_> = match module {
            "main" | "lib" => Vec::new(),
            _ => module
                .strip_suffix("/mod")
                .unwrap_or(module)
                .split('/')
                .map(str::to_owned)
                .collect(),
        };
        for (inline, path) in paths.paths {
            let Some(root) = path.first() else { continue };
            let relative = matches!(root.as_str(), "crate" | "super" | "self");
            let mut target = scope.clone();
            target.extend(inline);
            // Bare paths may name a child module or an external crate. Never
            // resolve an unknown name back to the enclosing module itself.
            let base = if relative { 0 } else { target.len() };
            for segment in &path {
                match segment.as_str() {
                    "crate" => target.clear(),
                    "super" => {
                        target.pop();
                    }
                    "self" => (),
                    other => target.push(other.to_owned()),
                }
            }
            if let Some(dest) = self.target(&target, base) {
                if let Some(from) = module.strip_prefix("ui/").and_then(|f| f.split('/').next())
                    && from != "mod"
                    && let [root, to, ..] = target.as_slice()
                    && root == "ui"
                {
                    if from != to {
                        graph.insert((from.to_owned(), to.clone()));
                    } else if from == "research"
                        && let Some(origin) = scope.get(2)
                        && let Some(destination) = target.get(2)
                        && origin != destination
                        && self.files.contains(&format!("ui/research/{destination}"))
                    {
                        graph.insert((
                            format!("research/{origin}"),
                            format!("research/{destination}"),
                        ));
                    }
                }
                if dest.name != origin.name && !origin.allow.contains(&dest.name) {
                    errors.push(format!(
                        "{module}: {} -> {} ({})",
                        origin.name,
                        dest.name,
                        path.join("::")
                    ));
                }
            } else if (self.layers.iter().any(|l| l.external_allow.contains(root))
                || matches!(
                    root.as_str(),
                    "reference_storage"
                        | "reference_runtime"
                        | "reference_inference"
                        | "reference_import"
                        | "reference_pdf"
                        | "reference_services"
                        | "gpui"
                        | "gpui_kit"
                        | "reqwest"
                ))
                && !origin.external_allow.contains(root)
            {
                errors.push(format!("{module}: {} -> {root}", origin.name));
            }
        }
        Ok(errors)
    }

    fn inspect(&self, dir: &Path, graph: &mut BTreeSet<(String, String)>) -> Result<Vec<String>> {
        let mut problems = Vec::new();
        let name = dir
            .file_name()
            .ok_or("missing crate name")?
            .to_string_lossy();
        for module in &self.files {
            let path = dir.join("src").join(format!("{module}.rs"));
            let errors = self
                .check_edges(module, &fs::read_to_string(path)?, graph)
                .map_err(|e| format!("{name}/src/{module}.rs: {e}"))?;
            problems.extend(errors.into_iter().map(|e| format!("{name}/src/{e}")));
        }
        Ok(problems)
    }
}

#[derive(Default)]
struct Paths {
    inline: Vec<String>,
    paths: BTreeSet<(Vec<String>, Vec<String>)>,
}

impl Paths {
    fn imports(&mut self, mut prefix: Vec<String>, tree: &UseTree) {
        match tree {
            UseTree::Path(p) => {
                prefix.push(p.ident.unraw().to_string());
                return self.imports(prefix, &p.tree);
            }
            UseTree::Group(g) => {
                for item in &g.items {
                    self.imports(prefix.clone(), item);
                }
                return;
            }
            UseTree::Name(n) => prefix.push(n.ident.unraw().to_string()),
            UseTree::Rename(n) => prefix.push(n.ident.unraw().to_string()),
            UseTree::Glob(_) => (),
        }
        self.paths.insert((self.inline.clone(), prefix));
    }
}

impl<'ast> Visit<'ast> for Paths {
    // Scope restrictions name a visibility boundary, not a dependency.
    fn visit_visibility(&mut self, _: &'ast syn::Visibility) {}

    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        self.inline.push(item.ident.unraw().to_string());
        visit::visit_item_mod(self, item);
        self.inline.pop();
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        self.imports(Vec::new(), &item.tree);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        if path.segments.len() > 1 {
            self.paths.insert((
                self.inline.clone(),
                path.segments
                    .iter()
                    .map(|s| s.ident.unraw().to_string())
                    .collect(),
            ));
        }
        visit::visit_path(self, path);
    }
}

#[test]
fn research_checks_include_views_and_reject_direct_persistence() -> Result<()> {
    let rules = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")))?;
    let mut graph = BTreeSet::new();
    for (from, to) in [
        (
            "ui/research/gallery",
            "use crate::ui::research::grid::header;",
        ),
        (
            "ui/research/grid",
            "use crate::ui::research::gallery::preview;",
        ),
    ] {
        let violations = rules.check_edges(from, to, &mut graph)?;
        assert!(
            !violations.is_empty(),
            "table and gallery must remain independent"
        );
    }
    assert!(ui_cycle(graph).is_some());
    for source in [
        "use reference_storage::SqliteStore;",
        "fn call(){ reference_storage::SqliteStore::open(path); }",
    ] {
        for module in [
            "ui/research",
            "ui/research/grid",
            "ui/research/gallery",
            "ui/research/finding",
            "ui/research/dashboard/groups",
        ] {
            assert!(
                !rules.check(module, source)?.is_empty(),
                "{module} must delegate persistence"
            );
        }
    }
    Ok(())
}

#[test]
fn every_screen_delegates_database_work_to_a_headless_service() -> Result<()> {
    let rules = Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")))?;
    for module in &rules.files {
        if module.starts_with("ui/") {
            assert!(
                !rules
                    .check(module, "use reference_storage::SqliteStore;")?
                    .is_empty(),
                "UI module still allows storage: {module}"
            );
        }
    }
    Ok(())
}
