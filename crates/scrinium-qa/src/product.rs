//! Exact per-target exceptions for indirect dependencies of the shipped application.
use crate::error::Result;
use regex::Regex;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    process::Command,
};

const LINUX: &str = "x86_64-unknown-linux-gnu";
const WINDOWS: &str = "x86_64-pc-windows-gnu";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exception {
    reason: String,
    #[serde(default)]
    linux: Vec<String>,
    #[serde(default)]
    windows: Vec<String>,
}

// Package name -> resolved version -> immediate parents for diagnostics.
type Edges = BTreeMap<String, BTreeMap<String, BTreeSet<String>>>;

/// Check both release targets against the reviewed versions in the repository.
pub fn check() -> Result<()> {
    let config = fs::read_to_string("qa/product-duplicates.toml")?;
    verify(&config, &tree(LINUX)?, &tree(WINDOWS)?)
}

fn tree(target: &str) -> Result<String> {
    // Restrict the graph to the product feature set, excluding host tools and tests.
    let output = Command::new("cargo")
        .args([
            "tree",
            "--locked",
            "--color",
            "never",
            "--manifest-path",
            "crates/scrinium-bib/Cargo.toml",
            "--package",
            "scrinium-bib",
            "--features",
            "library",
            "--target",
            target,
            "--edges",
            "normal,no-proc-macro",
            "--prefix",
            "depth",
            "--format",
            ":{p}",
        ])
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "cargo tree for {target}: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

fn verify(config: &str, linux: &str, windows: &str) -> Result<()> {
    let mut reviewed: BTreeMap<String, Exception> = toml::from_str(config)?;
    for (name, entry) in &mut reviewed {
        if entry.reason.trim().is_empty() || (entry.linux.is_empty() && entry.windows.is_empty()) {
            return Err(format!("empty product exception or reason: {name}").into());
        }
        // Ignore ordering but retain repeated entries so exact comparison rejects them.
        entry.linux.sort();
        entry.windows.sort();
    }

    // Two first-party declarations must agree even if they never build on the same OS.
    let mut direct = Edges::new();
    let mut problems = Vec::new();
    for (target, tree) in [(LINUX, linux), (WINDOWS, windows)] {
        let duplicates =
            conflicts(tree, &mut direct).map_err(|error| format!("{target}: {error}"))?;
        for name in reviewed
            .keys()
            .chain(duplicates.keys())
            .collect::<BTreeSet<_>>()
        {
            let expected: &[String] = match reviewed.get(name) {
                Some(entry) if target == LINUX => &entry.linux,
                Some(entry) => &entry.windows,
                None => &[],
            };
            let actual = duplicates.get(name);
            let versions = actual.into_iter().flat_map(|edges| edges.keys());
            if !versions.eq(expected) {
                problems.push(format!(
                    "{target}: {name}, reviewed {expected:?}, found {actual:?}"
                ));
            }
        }
        println!(
            "{target}: checked {} product version conflicts",
            duplicates.len()
        );
    }
    for (name, sources) in direct {
        if sources.len() > 1 {
            problems.push(format!("multiple direct versions of {name}: {sources:?}"));
        }
    }
    if !problems.is_empty() {
        return Err(problems.join("\n").into());
    }
    Ok(())
}

fn conflicts(tree: &str, direct: &mut Edges) -> Result<Edges> {
    // The colon separates Cargo's depth from package names beginning with a digit.
    let row = Regex::new(
        r"^(\d+):([A-Za-z0-9_-]+) v([0-9]+\.[0-9]+\.[0-9]+[A-Za-z0-9.+-]*)(?: \((.+)\))?$",
    )?;
    let mut path: Vec<(&str, bool)> = Vec::new();
    let mut all = Edges::new();
    let mut seen = BTreeMap::new();
    let mut runtime = false;
    for line in tree.lines() {
        let captures = row
            .captures(line.strip_suffix(" (*)").unwrap_or(line))
            .ok_or_else(|| format!("invalid cargo tree entry: {line}"))?;
        let depth: usize = captures.get(1).ok_or("missing depth")?.as_str().parse()?;
        let name = captures.get(2).ok_or("missing package name")?.as_str();
        let version = captures.get(3).ok_or("missing version")?.as_str();
        let source = captures.get(4).map(|item| item.as_str());
        let local = source.is_some_and(|item| Path::new(item).has_root());
        if depth > path.len()
            || (depth == 0 && (!path.is_empty() || name != "scrinium-bib" || !local))
        {
            return Err(format!("invalid cargo tree root or depth: {line}").into());
        }
        if let Some(previous) = seen.insert((name, version), source)
            && previous != source
        {
            return Err(format!("conflicting sources for {name} {version}").into());
        }
        path.truncate(depth);
        if let Some(&(parent, owned)) = path.last() {
            if parent == "scrinium-bib" && name == "reference-runtime" && local {
                runtime = true;
            }
            record(&mut all, parent, name, version);
            if owned {
                record(direct, parent, name, version);
            }
        }
        path.push((name, local));
    }
    if !runtime {
        return Err("missing application runtime in cargo tree".into());
    }
    all.retain(|_, versions| versions.len() > 1);
    Ok(all)
}

fn record(edges: &mut Edges, parent: &str, name: &str, version: &str) {
    edges
        .entry(name.into())
        .or_default()
        .entry(version.into())
        .or_default()
        .insert(parent.into());
}

#[cfg(test)]
mod tests;
