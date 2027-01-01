//! Versioned input and execution contract shared by measurement and collection.
use crate::error::Result;
use serde_json::{Map, Value};

// The Rust driver changed observation boundaries. Keep archived v1 records
// readable without treating them as v2 measurements.
pub(crate) const MEASUREMENT_VERSION: u64 = 2;

pub(crate) fn version(record: &Value) -> Result<u64> {
    match record["measurement_version"].as_u64() {
        Some(v @ (1 | MEASUREMENT_VERSION)) => Ok(v),
        _ => Err("unsupported measurement version".into()),
    }
}

pub(crate) const MEMORY: &[&str] = &["L01", "L02", "L03", "M01-docx", "M01-odt", "M02"];
const STRESS: &[&str] = &["S01", "S02", "S03"];

/// Ordered workload IDs. Diagnostic selections cannot narrow a normal run.
pub fn cases(suite: &str, selection: &str) -> Result<Vec<&'static str>> {
    if !matches!(selection, "L01" | "L02" | "L03" | "M01" | "M02") {
        return Err("unknown diagnostic selection".into());
    }
    Ok(match suite {
        "quick" | "lifecycle" => vec!["L01", "L02", "L03"],
        "memory" => MEMORY.to_vec(),
        "standard" => [MEMORY, &["Q01", "Q02", "Q03", "Q04"]].concat(),
        "allocation" => vec!["A01"],
        "stress" => STRESS.to_vec(),
        "soak" => vec!["T01"],
        "weekly" => [STRESS, &["A01", "T01"]].concat(),
        "diagnose" => std::iter::once("control")
            .chain(
                MEMORY
                    .iter()
                    .copied()
                    .filter(|id| id.starts_with(selection)),
            )
            .chain(["A01"])
            .collect(),
        _ => return Err("unknown suite".into()),
    })
}

pub(crate) fn repetitions(suite: &str) -> (usize, usize) {
    match suite {
        "quick" | "lifecycle" => (4, 1),
        "diagnose" => (32, 60),
        _ => (16, 60),
    }
}

pub(crate) fn conditions(manifest: &Value, case: &str) -> Result<Map<String, Value>> {
    let suite = manifest["suite"].as_str().ok_or("missing suite")?;
    let fixture = match case {
        "Q01" => "standard-1k-10k-100k-styles-100k",
        "Q02" => "library-100k",
        "S01" => "endnote-1000",
        "Q03" => "pdf-research",
        "Q04" => "fixed-128-129-257",
        "S03" => "rich-skew-100k",
        "A01" => "standard-1k",
        _ => case,
    };
    let profile = match case {
        "Q01" => "release+debug-styles",
        "S03" => "release+debug-tests",
        "A01" => "release+heap",
        _ => "debug",
    };
    let screen = MEMORY.contains(&case) || matches!(case, "Q02" | "control" | "T01");
    let mut key = Map::new();
    for field in ["measurement_version", "platform", "cpu", "runner"] {
        key.insert(field.into(), manifest[field].clone());
    }
    key.insert("case".into(), case.into());
    key.insert("fixture".into(), format!("{fixture}-v1").into());
    key.insert(
        "seed".into(),
        matches!(case, "Q01" | "S03" | "A01").then_some(17).into(),
    );
    key.insert("profile".into(), profile.into());
    key.insert("workers".into(), 1.into());
    key.insert("cache".into(), "fresh-fixture".into());
    key.insert(
        "display".into(),
        screen.then_some("Xvfb-1602x911x24-software").into(),
    );
    key.insert(
        "cycles".into(),
        MEMORY
            .contains(&case)
            .then_some(repetitions(suite).0)
            .into(),
    );
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn one_plan_per_suite_and_only_known_diagnostics() -> Result<()> {
        assert_eq!(cases("quick", "L03")?, ["L01", "L02", "L03"]);
        assert_eq!(cases("weekly", "L03")?, ["S01", "S02", "S03", "A01", "T01"]);
        assert_eq!(
            cases("diagnose", "M01")?,
            ["control", "M01-docx", "M01-odt", "A01"]
        );
        assert_eq!(
            cases("standard", "L03")?,
            [
                "L01", "L02", "L03", "M01-docx", "M01-odt", "M02", "Q01", "Q02", "Q03", "Q04"
            ]
        );
        assert!(cases("diagnose", "perf:custom").is_err());
        assert!(cases("standard", "M02-editor").is_err());
        assert!(cases("other", "L03").is_err());
        Ok(())
    }

    #[test]
    fn standard_and_weekly_profiles_retain_existing_measurement_keys() -> Result<()> {
        let manifest = json!({"measurement_version":1,"platform":"Linux-x86_64","cpu":"test","runner":"ubuntu-24.04","suite":"standard"});
        let screen = Value::Object(conditions(&manifest, "M01-docx")?);
        assert_eq!(
            screen,
            json!({
                "measurement_version":1, "case":"M01-docx", "fixture":"M01-docx-v1", "seed":null,
                "platform":"Linux-x86_64","cpu":"test","runner":"ubuntu-24.04","profile":"debug",
                "workers":1, "display":"Xvfb-1602x911x24-software","cache":"fresh-fixture","cycles":16
            })
        );
        let search = Value::Object(conditions(&manifest, "Q01")?);
        assert_eq!(search["fixture"], "standard-1k-10k-100k-styles-100k-v1");
        assert_eq!(search["seed"], 17);
        assert_eq!(search["profile"], "release+debug-styles");
        assert!(search["display"].is_null());
        assert_eq!(conditions(&manifest, "A01")?["profile"], "release+heap");
        assert_eq!(
            conditions(&manifest, "S03")?["profile"],
            "release+debug-tests"
        );
        Ok(())
    }
}
