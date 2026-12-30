//! Enforce Mille's desktop boundaries on qualified paths and grouped imports.
use serde::Deserialize;
use std::{collections::BTreeSet, error::Error, fs, path::Path};
use syn::{
    UseTree,
    visit::{self, Visit},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[test]
fn actual_mille_rules_reject_reverse_edges() -> Result<()> {
    let rules = Rules::load()?;
    for (origin, source) in [
        ("domain/form", "use reference_storage::SqliteStore;"),
        ("domain/form", "fn call() { crate::ui::start(); }"),
        (
            "contracts/search",
            "use crate::{policy::Mode, ui::LibraryView};",
        ),
        (
            "policy/order",
            "use super::super::services::worker as worker;",
        ),
        ("policy/mod", "fn run() { gpui::app(); }"),
        ("services/worker", "pub use crate::ui::*;"),
        ("services/mod", "use crate::ui::LibraryView;"),
        ("services/word_pages", "use super::word_documents::Output;"),
        ("config/mod", "#[cfg(windows)] use crate::ui::theme;"),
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
    assert!(
        rules
            .check("policy/order", "use crate::contracts::SearchField;")?
            .is_empty()
    );
    Ok(())
}

#[test]
fn all_desktop_rust_sources_follow_mille() -> Result<()> {
    let rules = Rules::load()?;
    let mut graph = BTreeSet::new();
    let problems = rules.inspect("src", &mut graph)?;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert_eq!(ui_cycle(graph), None);
    Ok(())
}

#[test]
fn reports_the_actual_cycle_even_with_unrelated_callers() -> Result<()> {
    let rules = Rules::load()?;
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
}

#[derive(Deserialize)]
struct Layer {
    name: String,
    paths: Vec<String>,
    allow: Vec<String>,
    external_allow: Vec<String>,
}

impl Rules {
    fn load() -> Result<Self> {
        let mut rules: Self = toml::from_str(include_str!("../../../mille.toml"))?;
        // Other crates have their own local module names in external_allow.
        rules.layers.retain(|l| {
            l.paths
                .iter()
                .any(|p| p.starts_with("crates/scrinium-bib/"))
        });
        Ok(rules)
    }

    fn owner(&self, module: &str) -> Option<&Layer> {
        let file = format!("crates/scrinium-bib/src/{module}.rs");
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

    // Mille 0.0.14 resolves crate:: from the repository root. Resolve paths
    // relative to this Cargo target instead and apply the same allow lists.
    fn target(&self, path: &[String]) -> Option<&Layer> {
        for depth in (1..=path.len()).rev() {
            let module = path[..depth].join("/");
            if let Some(layer) = self
                .owner(&module)
                .or_else(|| self.owner(&format!("{module}/mod")))
            {
                return Some(layer);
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
        for (inline, path) in paths.paths {
            let Some(root) = path.first() else { continue };
            if matches!(root.as_str(), "crate" | "super" | "self") {
                let mut target: Vec<_> = module.split('/').map(str::to_string).collect();
                if target.last().is_some_and(|n| n == "mod" || n == "main") {
                    target.pop();
                }
                target.extend(inline);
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
                if let Some(from) = module.strip_prefix("ui/").and_then(|f| f.split('/').next())
                    && from != "mod"
                    && let [root, to, ..] = target.as_slice()
                    && root == "ui"
                    && from != to
                {
                    graph.insert((from.to_owned(), to.clone()));
                }
                if let Some(dest) = self.target(&target)
                    && dest.name != origin.name
                    && !origin.allow.contains(&dest.name)
                {
                    errors.push(format!(
                        "{module}: {} -> {} ({})",
                        origin.name,
                        dest.name,
                        path.join("::")
                    ));
                }
            } else if self.layers.iter().any(|l| l.external_allow.contains(root))
                && !origin.external_allow.contains(root)
            {
                errors.push(format!("{module}: {} -> {root}", origin.name));
            }
        }
        Ok(errors)
    }

    fn inspect(&self, dir: &str, graph: &mut BTreeSet<(String, String)>) -> Result<Vec<String>> {
        let mut problems = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                problems.extend(self.inspect(path.to_str().ok_or("invalid source path")?, graph)?);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let module = path.strip_prefix(Path::new("src"))?.with_extension("");
                problems.extend(self.check_edges(
                    &module.to_string_lossy().replace('\\', "/"),
                    &fs::read_to_string(path)?,
                    graph,
                )?);
            }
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
                prefix.push(p.ident.to_string());
                return self.imports(prefix, &p.tree);
            }
            UseTree::Group(g) => {
                for item in &g.items {
                    self.imports(prefix.clone(), item);
                }
                return;
            }
            UseTree::Name(n) => prefix.push(n.ident.to_string()),
            UseTree::Rename(n) => prefix.push(n.ident.to_string()),
            UseTree::Glob(_) => (),
        }
        self.paths.insert((self.inline.clone(), prefix));
    }
}

impl<'ast> Visit<'ast> for Paths {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        self.inline.push(item.ident.to_string());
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
                path.segments.iter().map(|s| s.ident.to_string()).collect(),
            ));
        }
        visit::visit_path(self, path);
    }
}
