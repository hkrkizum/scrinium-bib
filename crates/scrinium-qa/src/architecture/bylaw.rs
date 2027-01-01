//! Audit resolved module edges, including cycles entirely within one Mille layer.
use super::policy::Names;
use crate::error::Result;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) type Graph = BTreeMap<String, Names>;

pub(super) fn acyclic(graph: &Graph) -> Result<()> {
    let mut pending = graph.clone();
    while !pending.is_empty() {
        let leaves: Names = pending
            .iter()
            .filter(|(_, edges)| edges.is_empty())
            .map(|(name, _)| name.clone())
            .collect();
        if leaves.is_empty() {
            let first = pending.keys().next().ok_or("missing edge")?;
            let mut cursor = first;
            let mut chain = Vec::new();
            while !chain.contains(&cursor) {
                chain.push(cursor);
                cursor = pending
                    .get(cursor)
                    .and_then(|edges| edges.first())
                    .ok_or_else(|| format!("undeclared target {cursor}"))?;
            }
            chain.push(cursor);
            return Err(format!("cycle through {chain:?}").into());
        }
        for item in &leaves {
            pending.remove(item);
        }
        for edges in pending.values_mut() {
            edges.retain(|name| !leaves.contains(name));
        }
    }
    Ok(())
}

fn module<'a>(edge: &'a Value, key: &str) -> Result<&'a str> {
    edge[key]["id"]
        .as_str()
        .and_then(|s| s.split_once("::"))
        .map(|(_, s)| s)
        .ok_or_else(|| format!("missing {key} module").into())
}

fn layer(name: &str, module: &str) -> String {
    let mut parts = module.split("::");
    let target = parts.next().unwrap_or_default();
    if target != name.replace('-', "_") {
        target.replace('_', "-")
    } else {
        parts.next().unwrap_or("root").to_string()
    }
}

// Visibility qualifiers and re-exports alone are not actual dependency edges.
// A concrete path on the same edge still counts.
fn substantive(edge: &Value) -> Result<bool> {
    let evidence = edge["evidence"]
        .as_array()
        .filter(|items| !items.is_empty())
        .ok_or("missing evidence")?;
    for entry in evidence {
        let kind = entry["kind"].as_str().ok_or("missing evidence kind")?;
        if kind == "re-export" {
            continue;
        }
        if matches!(kind, "path" | "use")
            && matches!(
                entry["description"].as_str(),
                Some("super" | "self" | "crate")
            )
        {
            continue;
        }
        return Ok(true);
    }
    Ok(false)
}

pub(super) fn check_modules(name: &str, edges: &[Value], allowed: &Graph) -> Result<usize> {
    if edges.is_empty() {
        return Err(format!("no module edges for {name}, check targets and selectors").into());
    }
    let mut graph = Graph::new();
    let mut count = 0;
    for edge in edges {
        if !substantive(edge)? {
            continue;
        }
        let from = module(edge, "origin")?;
        let to = module(edge, "target")?;
        if from == to {
            continue;
        }
        let source = layer(name, from);
        let dest = layer(name, to);
        if source != dest
            && !allowed
                .get(&source)
                .is_some_and(|values| values.contains(&dest))
        {
            return Err(format!("{name}: {source} -> {dest} forbidden ({from} -> {to})").into());
        }
        graph.entry(from.into()).or_default().insert(to.into());
        graph.entry(to.into()).or_default();
        count += 1;
    }
    acyclic(&graph).map_err(|e| format!("{name} module {e}"))?;
    Ok(count)
}

pub(super) fn rules<'a>(
    report: &'a Value,
    ids: &[String],
) -> Result<BTreeMap<&'a str, &'a [Value]>> {
    let report = &report["report"];
    let diagnostics = &report["analysis_diagnostics"];
    if !diagnostics.as_array().is_some_and(Vec::is_empty) {
        return Err(format!("incomplete bylaw analysis: {diagnostics}").into());
    }
    let mut pending: BTreeSet<_> = ids.iter().map(String::as_str).collect();
    if pending.len() != ids.len() || !pending.contains("workspace-cycles") {
        return Err("duplicate bylaw rule or missing workspace-cycles".into());
    }
    let mut edges = BTreeMap::new();
    for result in report["rule_results"]
        .as_array()
        .ok_or("missing bylaw rules")?
    {
        let name = result["rule_id"].as_str().ok_or("unnamed rule")?;
        let violations = result["violations"]
            .as_array()
            .ok_or("missing violations")?;
        if !pending.remove(name) {
            return Err(format!("unknown or duplicate rule: {name}").into());
        }
        // Only generated edge probes use informational violations as data.
        // Every other rule, including desktop and runtime slices, must pass.
        if let Some(package) = name.strip_suffix("-edges") {
            edges.insert(package, violations.as_slice());
        } else if !violations.is_empty() {
            return Err(format!("failed bylaw rule {name}: {violations:?}").into());
        }
    }
    if !pending.is_empty() || edges.is_empty() {
        return Err(format!("missing bylaw reports or edge probes: {pending:?}").into());
    }
    Ok(edges)
}
