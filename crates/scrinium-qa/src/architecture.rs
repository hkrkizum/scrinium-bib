//! File coverage, manifest review and semantic dependency checks.
mod bylaw;
mod policy;

use self::bylaw::{Graph, acyclic, check_modules, rules};
use self::policy::{Dependencies, Manifest, Names, Safety, check_dependencies};
use crate::error::Result;
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Clone, Deserialize)]
struct Layer {
    name: String,
    paths: Vec<String>,
    dependency_mode: String,
    external_mode: String,
    allow: Names,
    external_allow: Names,
}

#[derive(Deserialize)]
struct Policy {
    layers: Vec<Layer>,
}

fn load(path: &str) -> Result<Vec<Layer>> {
    Ok(toml::from_str::<Policy>(&fs::read_to_string(path)?)?.layers)
}

fn graph(layers: &[Layer]) -> Graph {
    layers
        .iter()
        .map(|layer| (layer.name.clone(), layer.allow.clone()))
        .collect()
}

fn owners<'a>(layers: &'a [Layer], files: &[String]) -> Result<BTreeMap<String, &'a Layer>> {
    let mut assigned = BTreeMap::new();
    let graph = graph(layers);
    if graph.is_empty() || graph.len() != layers.len() {
        return Err("missing or duplicate layer name".into());
    }
    acyclic(&graph)?;
    for layer in layers {
        if layer.dependency_mode != "opt-in" || layer.external_mode != "opt-in" {
            return Err(format!(
                "{}: require explicit internal and external edges",
                layer.name
            )
            .into());
        }
        let old = assigned.len();
        for file in files {
            let matches = layer.paths.iter().any(|pattern| {
                if pattern.ends_with("/**") {
                    file.starts_with(pattern.trim_end_matches("**"))
                } else {
                    file == pattern
                }
            });
            if matches && assigned.insert(file.clone(), layer).is_some() {
                return Err(format!("overlapping layers: {file}").into());
            }
        }
        if old == assigned.len() {
            return Err(format!("empty layer: {}", layer.name).into());
        }
    }
    if let Some(missing) = files.iter().find(|file| !assigned.contains_key(*file)) {
        return Err(format!("Rust source without a layer: {missing}").into());
    }
    Ok(assigned)
}

fn check_package(
    directory: &str,
    manifest: &Manifest,
    files: &BTreeMap<String, &Layer>,
    crates: &BTreeMap<String, &Layer>,
) -> Result<()> {
    let prefix = format!("{directory}/");
    let mut local = vec![];
    let mut allowed = Dependencies::default();
    for (path, layer) in files {
        let Some(file) = path.strip_prefix(&prefix) else {
            continue;
        };
        let section = if file.starts_with("src/") {
            local.push(file.to_string());
            &mut allowed.src
        } else if file == "build.rs" {
            &mut allowed.build
        } else if file.starts_with("examples/") || file.starts_with("tests/") {
            &mut allowed.tests
        } else {
            return Err(format!("unexpected Rust file {file}").into());
        };
        section.extend(layer.external_allow.iter().cloned());
    }
    let layers = load(&format!("{directory}/mille.toml"))?;
    owners(&layers, &local)?;
    if layers.len() < 2 {
        return Err("a crate requires more than a single catch-all layer".into());
    }
    let name = directory
        .strip_prefix("crates/")
        .ok_or("invalid crate path")?
        .replace('-', "_");
    let outer = crates.get(&name).ok_or("missing crate policy")?;
    let external: Names = layers
        .iter()
        .flat_map(|layer| layer.external_allow.iter().cloned())
        .collect();
    let edges: Names = external
        .iter()
        .filter_map(|ext| crates.get(ext))
        .map(|layer| layer.name.clone())
        .filter(|name| *name != outer.name)
        .collect();
    if edges != outer.allow || external != outer.external_allow {
        return Err(format!(
            "disagreeing local and workspace allowances: {:?}, {:?}",
            &edges ^ &outer.allow,
            &external ^ &outer.external_allow
        )
        .into());
    }
    let library = manifest
        .get("lib")
        .and_then(|lib| lib.get("name"))
        .or_else(|| manifest.get("package").and_then(|pkg| pkg.get("name")))
        .and_then(toml::Value::as_str)
        .ok_or("missing package name")?
        .replace('-', "_");
    allowed.src.remove(&library);
    check_dependencies(manifest, &allowed)
}

/// Check Git's NUL-delimited list of tracked and new sources, including inactive configurations.
pub fn check(listing: &str) -> Result<()> {
    let guards = Safety::new()?;
    let mut sources = Vec::new();
    let mut packages = BTreeMap::new();
    let mut workspace = false;
    for path in listing
        .split('\0')
        .filter(|entry| Path::new(entry).is_file())
    {
        let source = fs::read_to_string(path)?;
        if path.ends_with(".rs") {
            guards.source(path, &source)?;
            sources.push(path.to_owned());
        } else if path.ends_with("Cargo.toml") {
            let manifest: Manifest = toml::from_str(&source)?;
            guards.manifest(path, &manifest)?;
            if let Some(directory) = path.strip_suffix("/Cargo.toml") {
                packages.insert(directory, manifest);
            } else {
                workspace = true;
            }
        }
    }
    let layers = load("mille.toml")?;
    let files = owners(&layers, &sources)?;
    let mut crates = BTreeMap::new();
    for layer in &layers {
        for path in &layer.paths {
            if let Some(directory) = path
                .strip_suffix("/src/**")
                .and_then(|path| path.strip_prefix("crates/"))
                && crates.insert(directory.replace('-', "_"), layer).is_some()
            {
                return Err(format!("duplicate crate policy: {directory}").into());
            }
        }
    }
    if !workspace || packages.len() != crates.len() {
        return Err("unexpected Cargo workspace layout".into());
    }
    if !layers.iter().any(|layer| {
        layer.name == "domain" && layer.allow.is_empty() && layer.external_allow.is_empty()
    }) {
        return Err("domain cannot import external dependencies".into());
    }
    for (path, manifest) in &packages {
        check_package(path, manifest, &files, &crates).map_err(|e| format!("{path}: {e}"))?;
    }
    println!(
        "Checked {} Rust sources and {} packages",
        sources.len(),
        packages.len()
    );
    Ok(())
}

/// Verify exactly one report for each requested package.
pub fn verify(report: &Value, packages: &[String]) -> Result<()> {
    let groups = rules(report, packages)?;
    for package in packages {
        let layers = load(&format!("crates/{package}/mille.toml"))?;
        let edges = groups
            .get(format!("{package}-edges").as_str())
            .ok_or("missing package")?;
        let count = check_modules(package, edges, &graph(&layers))?;
        println!("{package}: {count} module edges checked");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
