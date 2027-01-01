//! Validate public Performance evidence without changing reviewed baselines.
use crate::{error::Result, plan};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

const REPO: &str = "hkrkizum/scrinium-bib";
const URL: &str = "https://github.com/hkrkizum/scrinium-bib/actions/runs/";
const MINIMUM: usize = 5;

fn hash_valid(value: &Value) -> bool {
    value.as_str().is_some_and(|sha| {
        matches!(sha.len(), 40 | 64)
            && sha
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}

fn cpu(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|name| !name.trim().is_empty())
        .ok_or_else(|| "missing runner CPU".into())
}

pub(crate) fn valid(value: &Value) -> bool {
    value
        .as_f64()
        .is_some_and(|number| number.is_finite() && number >= 0.0)
}

fn evidence(log: impl BufRead) -> Result<Vec<Value>> {
    let mut rows = vec![];
    for line in log.lines() {
        let line = line?;
        if let Some((prefix, record)) = line.split_once("PERF_RESULT ")
            && (prefix.is_empty() || prefix.ends_with(char::is_whitespace))
            && record.starts_with('{')
        {
            rows.push(serde_json::from_str(record)?);
        }
    }
    Ok(rows)
}

struct Run {
    source: Value,
    cpu: String,
    version: u64,
    rows: Vec<Value>,
}

fn verify(id: u64, meta: &Value, rows: Vec<Value>) -> Result<Run> {
    let url = format!("{URL}{id}");
    let attempt = meta["run_attempt"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("missing attempt")?;
    if id == 0
        || meta["id"] != id
        || meta["status"] != "completed"
        || meta["conclusion"] != "success"
        || !matches!(
            meta["event"].as_str(),
            Some("workflow_dispatch" | "schedule")
        )
        || meta["head_branch"] != "main"
        || meta["path"] != ".github/workflows/performance.yml"
        || meta["head_repository"]["full_name"] != REPO
        || meta["html_url"] != url
        || !hash_valid(&meta["head_sha"])
        || meta
            .get("repository")
            .is_some_and(|repo| repo["full_name"] != REPO || repo["private"] == true)
    {
        return Err("expected a successful public main Performance run".into());
    }
    let first = rows.first().ok_or("missing measurements")?;
    let suite = first["suite"]
        .as_str()
        .filter(|name| matches!(*name, "standard" | "weekly"))
        .ok_or("ineligible suite")?;
    let cases = plan::cases(suite, "L03")?;
    if rows.len() != cases.len() {
        return Err("incomplete or duplicated measurement".into());
    }
    let model = cpu(&first["cpu"])?;
    let version = plan::version(first)?;
    let expected = json!({"suite":suite,"runner":"ubuntu-24.04","cpu":model,"platform":"Linux-x86_64","measurement_version":version});
    let run_id = id.to_string();
    let run_attempt = attempt.to_string();
    for (row, case) in rows.iter().zip(&cases) {
        let key = plan::conditions(&expected, case)?;
        let timings = row["timings"].as_object().ok_or("missing timings")?;
        if !matches!(row["status"].as_str(), Some("pass" | "warn"))
            || row["schema_version"] != 1
            || row["cases"] != json!(cases)
            || row["suite"] != suite
            || row["commit"] != meta["head_sha"]
            || row["run_id"] != run_id
            || row["attempt"] != run_attempt
            || key.iter().any(|(k, v)| row.get(k) != Some(v))
            || row.get("total_metrics").is_some_and(|n| n != timings.len())
            || timings.values().any(|metric| {
                !valid(&metric["median_ms"]) || metric["n"].as_u64().is_none_or(|n| n == 0)
            })
        {
            return Err(format!("invalid or incomparable measurement: {id} {case}").into());
        }
    }
    Ok(Run {
        source: json!({"commit":meta["head_sha"],"url":url}),
        cpu: model.into(),
        version,
        rows,
    })
}

struct Series {
    conditions: Value,
    medians: Vec<Value>,
    sources: Vec<Value>,
}

fn series(runs: &[&Run], progress: bool) -> Result<Value> {
    let mut groups: BTreeMap<(&str, &str), Series> = BTreeMap::new();
    for run in runs {
        for row in &run.rows {
            let case = row["case"].as_str().ok_or("missing case")?;
            let conditions = Value::Object(plan::conditions(row, case)?);
            for (name, metric) in row["timings"].as_object().ok_or("missing timings")? {
                let group = groups.entry((case, name)).or_insert_with(|| Series {
                    conditions: conditions.clone(),
                    medians: vec![],
                    sources: vec![],
                });
                if group.conditions != conditions {
                    return Err("incompatible measurement conditions".into());
                }
                if row["status"] == "pass"
                    && metric["median_ms"].as_f64() != Some(0.0)
                    && metric["status"] != "warn"
                {
                    group.medians.push(metric["median_ms"].clone());
                    group.sources.push(run.source.clone());
                }
            }
        }
    }
    let mut result = json!({});
    for ((case, name), group) in groups {
        let count = group.sources.len();
        if progress {
            result[case][name] =
                json!({"accepted":count,"remaining":MINIMUM.saturating_sub(count)});
        } else if count >= MINIMUM {
            result[case][name] = json!({"conditions":group.conditions,"medians_ms":group.medians,"sources":group.sources});
        }
    }
    Ok(result)
}

fn collect(runs: &[Run], progress: bool, selected: Option<&str>) -> Result<Value> {
    let mut seen = BTreeSet::new();
    let mut groups: BTreeMap<&str, Vec<&Run>> = BTreeMap::new();
    let mut versions = BTreeSet::new();
    for run in runs {
        if !seen.insert(run.source["url"].as_str().ok_or("missing source")?) {
            return Err("duplicate run ID".into());
        }
        if selected.is_none_or(|name| name == run.cpu) {
            versions.insert(run.version);
            groups.entry(&run.cpu).or_default().push(run);
        }
    }
    if versions.len() > 1 {
        return Err("measurement versions differ: collect v1 and v2 run IDs separately".into());
    }
    if groups.is_empty() {
        return Err("no runs for selected CPU".into());
    }
    if progress {
        let mut result = json!({});
        for (name, samples) in groups {
            result[name] = series(&samples, true)?;
        }
        return Ok(result);
    }
    if groups.len() != 1 {
        return Err("different CPUs: select --cpu or use --progress".into());
    }
    let result = series(groups.values().next().ok_or("missing group")?, false)?;
    if result == json!({}) {
        return Err("no comparable series with five successful runs".into());
    }
    reviewed(&result)?;
    Ok(result)
}

/// Validate the checked-in reference set or a new review candidate.
pub fn reviewed(data: &Value) -> Result<()> {
    for (case, metrics) in data.as_object().ok_or("invalid baselines")? {
        for base in metrics.as_object().ok_or("invalid metrics")?.values() {
            let sources = base["sources"].as_array().ok_or("missing sources")?;
            let medians = base["medians_ms"].as_array().ok_or("missing medians")?;
            let conditions = &base["conditions"];
            cpu(&conditions["cpu"])?;
            plan::version(conditions)?;
            if sources.len() != medians.len()
                || sources.len() < MINIMUM
                || !medians.iter().all(valid)
                || conditions["case"] != case.as_str()
                || conditions["runner"] != "ubuntu-24.04"
                || ["absolute_ms", "relative"]
                    .iter()
                    .any(|field| base.get(*field).is_some_and(|value| !valid(value)))
            {
                return Err("invalid reference runs".into());
            }
            let mut seen = BTreeSet::new();
            for source in sources {
                let id = source["url"]
                    .as_str()
                    .and_then(|s| s.strip_prefix(URL))
                    .ok_or("invalid source URL")?;
                if id.is_empty()
                    || id.starts_with('0')
                    || !id.bytes().all(|b| b.is_ascii_digit())
                    || !seen.insert(id)
                    || !hash_valid(&source["commit"])
                {
                    return Err("invalid reference provenance".into());
                }
            }
        }
    }
    Ok(())
}

/// Verify each fetched run before grouping measurements. Never write baselines.
pub fn from_logs(
    directory: &Path,
    ids: &[String],
    progress: bool,
    selected: Option<&str>,
) -> Result<Value> {
    let mut runs = vec![];
    for input in ids {
        let id: u64 = input.parse()?;
        let meta: Value =
            serde_json::from_reader(File::open(directory.join(format!("{id}.json")))?)?;
        let rows = evidence(BufReader::new(File::open(
            directory.join(format!("{id}.log")),
        )?))?;
        let run = verify(id, &meta, rows)?;
        let first = run.rows.first().ok_or("empty run")?;
        eprintln!(
            "{} {} v{} {} {}",
            run.source["url"], first["suite"], run.version, run.cpu, first["image"]
        );
        runs.push(run);
    }
    collect(&runs, progress, selected)
}
#[cfg(test)]
mod tests;
