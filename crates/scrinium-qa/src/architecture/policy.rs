//! Inspect all manifests and source files, including inactive target-specific code.
pub(super) type Manifest = toml::Table;
pub(super) type Names = std::collections::BTreeSet<String>;
use crate::error::Result;
use regex::Regex;

pub(super) struct Safety {
    suppressions: Regex,
    unchecked: Regex,
}

impl Safety {
    pub(super) fn new() -> Result<Self> {
        Ok(Self {
            suppressions: Regex::new(concat!(
                r"\b(?:allow|warn|expect)\s*\([^)]*\b(?:unsafe_code|unsafe_op_in_unsafe_fn|",
                r"undocumented_unsafe_blocks|missing_safety_doc)\b"
            ))?,
            unchecked: Regex::new(r"\bunsafe\s*(?:[{(]|\b(?:fn|impl|trait|extern)\b)")?,
        })
    }

    pub(super) fn source(&self, path: &str, source: &str) -> Result<()> {
        if self.suppressions.is_match(source) || self.unchecked.is_match(source) {
            return Err(format!("{path}: forbidden operation or relaxed safety lint").into());
        }
        Ok(())
    }

    pub(super) fn manifest(&self, path: &str, manifest: &Manifest) -> Result<()> {
        let root = path == "Cargo.toml";
        let entries = if root {
            manifest
                .get("workspace")
                .and_then(toml::Value::as_table)
                .ok_or("missing workspace")?
        } else {
            if !matches!(
                path.split('/').collect::<Vec<_>>().as_slice(),
                ["crates", _, "Cargo.toml"]
            ) {
                return Err(format!("{path}: package outside crates/").into());
            }
            manifest
        };
        let lints = entries
            .get("lints")
            .and_then(toml::Value::as_table)
            .ok_or_else(|| format!("{path}: missing lint declaration"))?;
        if !root
            && !manifest.contains_key("workspace")
            && lints.get("workspace").and_then(toml::Value::as_bool) == Some(true)
        {
            return Ok(());
        }
        for (group, rules) in [
            ("rust", &["unsafe_code"][..]),
            (
                "clippy",
                &["expect_used", "panic", "unreachable", "unwrap_used"][..],
            ),
        ] {
            for lint in rules {
                let level = lints
                    .get(group)
                    .and_then(|table| table.get(*lint))
                    .and_then(toml::Value::as_str);
                if level != Some("forbid") {
                    return Err(format!("{path}: {group}.{lint} must be forbid").into());
                }
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Dependencies {
    pub(super) src: Names,
    pub(super) build: Names,
    pub(super) tests: Names,
}

pub(super) fn check_dependencies(manifest: &Manifest, allowed: &Dependencies) -> Result<()> {
    let deps = |key: &str| {
        let targets = manifest
            .get("target")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flat_map(|map| map.values())
            .filter_map(toml::Value::as_table);
        std::iter::once(manifest)
            .chain(targets)
            .filter_map(|table| table.get(key).and_then(toml::Value::as_table))
            .flat_map(|table| table.keys())
            .map(|name| name.replace('-', "_"))
            .collect::<Names>()
    };
    for (key, reviewed) in [
        ("dependencies", &allowed.src),
        ("build-dependencies", &allowed.build),
    ] {
        let changes = &deps(key) ^ reviewed;
        if !changes.is_empty() {
            return Err(format!("review {key} and external_allow: {changes:?}").into());
        }
    }
    let missing = &deps("dev-dependencies") - &allowed.tests;
    if !missing.is_empty() {
        return Err(format!("unreviewed dev-dependencies: {missing:?}").into());
    }
    Ok(())
}
