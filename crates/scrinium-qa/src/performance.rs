//! Isolated scenario results and bounded, backwards-compatible reports.
use crate::{
    baseline::{self, valid},
    error::Result,
    metrics, plan, scenarios,
    workloads::Workloads,
};
use serde_json::{Value, json};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn checks(case: &str, data: &Value, cycles: usize) -> Result<Value> {
    if let Some(error) = data.get("error") {
        if !matches!(error.as_str(), Some("error" | "fail")) {
            return Err("invalid status".into());
        }
        return Ok(json!({"status":error,"reason":data["reason"]}));
    }
    if data["correct"] == false {
        return Ok(json!({"status":"fail","reason":"unexpected_result"}));
    }
    if case == "control" && data["duration_seconds"].as_f64().is_none_or(|d| d < 10.0) {
        return Err("incomplete control".into());
    }
    let missing = data["samples_ms"].as_object().is_none_or(|m| m.is_empty());
    if plan::MEMORY.contains(&case) || case == "control" {
        let status = metrics::evaluate(data, if case == "control" { 4 } else { cycles })?;
        if !matches!(status["status"].as_str(), Some("fail" | "error"))
            && (missing
                || ["first", "steady", "after_idle"]
                    .iter()
                    .any(|stage| !valid(&data[*stage]["anon_bytes"]))
                || !valid(&data["after_idle"]["peak_sampled_anon_bytes"]))
        {
            return Err("missing timing or memory stages".into());
        }
        return Ok(status);
    }
    if case == "T01" {
        let soak = scenarios::soak(data)?;
        if ["owned_workers_after_deadline", "remaining_subscriptions"]
            .iter()
            .any(|k| data["resources"][*k] != 0)
        {
            return Ok(json!({"status":"fail","reason":"resource_after_deadline"}));
        }
        return Ok(json!({"status":"pass","reason":"soak_verified","soak":soak}));
    }
    if matches!(case, "Q01" | "S03") {
        let size = if case == "Q01" { 3 } else { 2 };
        if data["measurements"]
            .as_object()
            .is_none_or(|m| m.len() != size)
            || missing
        {
            return Err("missing workload".into());
        }
        if case == "Q01" && data["styles"].as_object().is_none_or(|m| m.len() != 16) {
            return Err("missing styles".into());
        }
    }
    if case == "Q02"
        && (data["rows"] != 100000
            || !valid(&data["startup_ms"])
            || ["Elm", "Waterfall", "scroll"].iter().any(|k| {
                data["samples_ms"][*k]
                    .as_array()
                    .is_none_or(|v| v.len() < 30)
            }))
    {
        return Err("missing screen observation".into());
    }
    let required: &[&str] = match case {
        "Q02" => &["rows", "statements", "db_ms"],
        "Q03" => &["hashes", "pdf_bytes", "analysis_runs"],
        "Q04" => &["model_starts", "cache_hits", "retries"],
        "S02" => &["bytes_copied"],
        _ => &[],
    };
    if required.iter().any(|key| !valid(&data["counters"][*key])) {
        return Err("missing counter".into());
    }
    if case == "S01"
        && (data["checks"] != 6
            || data["counters"]["rows"] != 1000
            || data["counters"]["committed"] != 317)
    {
        return Err("missing recovery".into());
    }
    if case == "A01" {
        let heap = &data["allocation"];
        let peak = heap["peak_bytes"].as_u64().ok_or("missing peak")?;
        if heap["top"].as_array().is_none_or(|v| v.is_empty())
            || heap["overflow"] != 0
            || peak == 0
            || [
                "before_bytes",
                "after_bytes",
                "before_blocks",
                "after_blocks",
                "allocations",
            ]
            .iter()
            .any(|k| !valid(&heap[*k]))
            || heap["allocated_bytes"].as_u64().is_none_or(|v| peak > v)
            || heap["after_bytes"].as_u64().is_none_or(|v| v > peak)
        {
            return Err("allocation unavailable".into());
        }
    }
    Ok(json!({"status":"pass","reason":"operation_verified"}))
}

fn merge(target: &mut Value, fields: &Value) -> Result<()> {
    target
        .as_object_mut()
        .ok_or("invalid summary")?
        .extend(fields.as_object().ok_or("invalid fields")?.clone());
    Ok(())
}

fn rounded(seconds: f64) -> f64 {
    (seconds * 1000.0).round_ties_even() / 1000.0
}

fn score(manifest: &Value, case: &str, record: &Value, baselines: &Value) -> Result<Value> {
    if record["run"] != manifest["run"] || record["case"] != case || !valid(&record["elapsed_s"]) {
        return Err("stale measurement".into());
    }
    let data = &record["data"];
    let key = Value::Object(plan::conditions(manifest, case)?);
    let cycles = key["cycles"].as_u64().unwrap_or_default().try_into()?;
    let result = checks(case, data, cycles)?;
    let mut summary = key.clone();
    merge(&mut summary, &result)?;
    summary["elapsed_s"] = json!(rounded(
        record["elapsed_s"].as_f64().ok_or("missing duration")?
    ));
    summary["cycles_requested"] = key["cycles"].clone();
    summary["timings"] = json!({});
    for name in [
        "cycles_completed",
        "resources",
        "counters",
        "after_last_idle_app_mib",
        "startup_ms",
        "duration_seconds",
        "allocation",
        "library_anon_mib",
        "preview_anon_mib",
        "idle_anon_mib",
    ] {
        if let Some(value) = data.get(name) {
            summary[name] = value.clone();
        }
    }
    let mut timing = "not_comparable";
    if let Some(samples) = data.get("samples_ms") {
        for (name, values) in samples.as_object().ok_or("invalid timings")? {
            let mut row = metrics::distribution(values)?;
            let observed = row["median_ms"].as_f64().ok_or("missing median")?;
            merge(
                &mut row,
                &metrics::comparison(observed, &key, &baselines[case][name])?,
            )?;
            if let Some((group, metric)) = name.rsplit_once('.')
                && let Some(block) = data["measurements"].get(group)
            {
                row["first_ms"] = block["first_ms"][metric].clone();
                row["rows"] = block["rows"][metric].clone();
            }
            if let Some(first) = data["first_ms"].get(name) {
                row["first_ms"] = first.clone();
            }
            if row["status"] == "warn" {
                timing = "warn";
            } else if row["status"] == "ok" && timing == "not_comparable" {
                timing = "ok";
            }
            summary["timings"][name] = row;
        }
    }
    if data.get("after_idle").is_some()
        && matches!(result["status"].as_str(), Some("pass" | "warn"))
    {
        for (name, stage, key) in [
            (
                "peak_sampled_anon_mib",
                "after_idle",
                "peak_sampled_anon_bytes",
            ),
            ("after_last_idle_app_mib", "after_idle", "anon_bytes"),
            ("first_anon_mib", "first", "anon_bytes"),
            ("steady_anon_mib", "steady", "anon_bytes"),
        ] {
            summary[name] = json!(rounded(
                data[stage][key].as_f64().ok_or("missing sampled memory")? / 1048576.0
            ));
        }
    }
    if let Some(measurements) = data.get("measurements") {
        for (name, measurement) in measurements.as_object().ok_or("missing workload")? {
            for stage in ["seed", "build_index"] {
                let value = &measurement["first_ms"][stage];
                if !valid(value) {
                    return Err("missing setup timing".into());
                }
                summary["setup_ms"][name][stage] = value.clone();
            }
        }
    }
    if timing == "warn" && result["status"] == "pass" {
        summary["status"] = json!("warn");
        summary["reason"] = json!("median_regression");
    }
    summary["timing_comparison"] = json!(timing);
    Ok(summary)
}
fn read(path: &Path) -> Result<Value> {
    Ok(serde_json::from_reader(File::open(path)?)?)
}

fn write(path: &Path, data: &Value) -> Result<()> {
    let temp = path.with_extension("tmp");
    serde_json::to_writer(File::create(&temp)?, data)?;
    fs::rename(temp, path)?;
    Ok(())
}

fn report(root: &Path, baselines: &Value) -> Result<Vec<Value>> {
    let pointer = read(&root.join("latest.json"))?;
    let latest = pointer["run"]
        .as_str()
        .filter(|id| {
            id.starts_with("run-")
                && id.len() > 4
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        })
        .ok_or("invalid run")?;
    let directory = root.join(latest);
    let manifest = read(&directory.join("manifest.json"))?;
    plan::version(&manifest)?;
    if manifest["schema_version"] != 1 {
        return Err("unsupported schema".into());
    }
    let suite = manifest["suite"].as_str().ok_or("missing suite")?;
    let cases = plan::cases(
        suite,
        manifest["selection"].as_str().ok_or("missing selection")?,
    )?;
    if manifest["run"] != latest || manifest["cases"] != json!(cases) || cases.is_empty() {
        return Err("incomplete plan".into());
    }
    baseline::reviewed(baselines)?;
    let mut rows = vec![];
    for case in cases {
        let path = directory.join(format!("{case}.json"));
        let result = if path.exists() {
            match read(&path).and_then(|data| score(&manifest, case, &data, baselines)) {
                Ok(result) => result,
                Err(_) => json!({"status":"error","reason":"invalid_measurement"}),
            }
        } else {
            json!({"status":"error","reason":"missing_measurement"})
        };
        let mut row = manifest.clone();
        row["case"] = json!(case);
        merge(&mut row, &result)?;
        rows.push(row);
    }
    write(&directory.join("summary.json"), &json!(rows))?;
    Ok(rows)
}

fn cell(value: &Value) -> String {
    match value {
        Value::Null => "-".to_string(),
        Value::String(text) => text.clone(),
        _ => value.to_string(),
    }
}

fn render(rows: &[Value]) -> Result<String> {
    let first = rows.first().ok_or("empty performance report")?;
    let mut body=vec![
        "## Scrinium Bib performance".to_string(),String::new(),
        format!("Measurement v{}.", first["measurement_version"]),
        format!("Commit: {}. CPU: {}. Cases: {}. Missing: {}. Warnings: {}.",cell(&first["commit"]),cell(&first["cpu"]),rows.len(),rows.iter().filter(|row|row["reason"]=="missing_measurement").count(),rows.iter().filter(|row|row["status"]=="warn").count()),
        String::new(),
        "| Case | Status | Cycles | Wall s | RssAnon pattern | First / steady / sampled peak / idle (MiB) | Workers / subscriptions | Timing | Reason |".into(),
        "|---|---|---:|---:|---|---|---|---|---|".into()
    ];
    let mut timings = vec![];
    for row in rows {
        let case = cell(&row["case"]);
        let memory = if row.get("first_anon_mib").is_some() {
            [
                "first_anon_mib",
                "steady_anon_mib",
                "peak_sampled_anon_mib",
                "after_last_idle_app_mib",
            ]
            .map(|key| cell(&row[key]))
            .join(" / ")
        } else {
            "-".to_string()
        };
        let cells = [
            case.clone(),
            cell(&row["status"]),
            cell(&row["cycles_completed"]),
            cell(&row["elapsed_s"]),
            cell(&row["memory"]["pattern"]),
            memory,
            format!(
                "{} / {}",
                cell(&row["resources"]["owned_workers_after_deadline"]),
                cell(&row["resources"]["remaining_subscriptions"])
            ),
            cell(&row["timing_comparison"]),
            cell(&row["reason"]),
        ];
        body.push(format!("| {} |", cells.join(" | ")));
        if let Some(entries) = row["timings"].as_object() {
            for (name, values) in entries {
                let change = values["delta_ms"]
                    .as_f64()
                    .map_or_else(|| "-".to_owned(), |n| format!("{n:+.3}"));
                let median = values["median_ms"].as_f64().ok_or("missing median")?;
                let p95 = values["p95_ms"].as_f64().ok_or("missing p95")?;
                let note = if values["p95_reference_only"] == true {
                    "*"
                } else {
                    ""
                };
                timings.push(format!(
                    "| {case} / {name} | {} | {median:.3} | {p95:.3}{note} | {change} | {} |",
                    values["n"],
                    cell(&values["status"])
                ));
            }
        }
    }
    let mut command = format!("mise run perf:{}", cell(&first["suite"]));
    if first["suite"] == "diagnose" {
        command = format!(
            "with-env {{ SCRINIUM_PERF_CASE: {} }} {{ {command} }}",
            first["selection"]
        );
    }
    body.push(format!(
        "\nReproduce with `{command}` in the desktop shell.\n"
    ));
    body.push("* p95 for n < 30 is descriptive only. Screen times include polling. RSS growth alone does not establish a leak.".to_owned());
    if !timings.is_empty() {
        body.push("\n<details><summary>Timings (ms)</summary>\n\n| Case / stage | n | Median | p95 | Median change | Comparison |\n|---|---:|---:|---:|---:|---|".into());
        body.extend(timings);
        body.push("\n</details>".into());
    }
    Ok(body.join("\n"))
}

fn compact(row: &Value, count: usize) -> Result<String> {
    let limit = if matches!(row["case"].as_str(), Some("Q01" | "S03")) {
        120000
    } else {
        130000 / count
    };
    let encode = |value: &Value| -> Result<String> {
        Ok(format!("PERF_RESULT {}", serde_json::to_string(value)?))
    };
    let raw = encode(row)?;
    if raw.len() <= limit {
        return Ok(raw);
    }
    let mut reduced = row.clone();
    let mut timings = row["timings"]
        .as_object()
        .ok_or("missing timings")?
        .iter()
        .collect::<Vec<_>>();
    timings.sort_by_key(|(_, metric)| metric["status"] != "warn");
    reduced["timings"] = json!({});
    reduced["total_metrics"] = json!(timings.len());
    for (name, metric) in timings {
        reduced["timings"][name] = metric.clone();
        if encode(&reduced)?.len() > limit {
            reduced["timings"]
                .as_object_mut()
                .ok_or("invalid timings")?
                .remove(name);
            break;
        }
    }
    let result = encode(&reduced)?;
    if result.len() > limit {
        return Err("summary too large".into());
    }
    Ok(result)
}

fn root() -> PathBuf {
    env::var_os("SCRINIUM_PERF_OUT")
        .map_or_else(|| PathBuf::from("target/performance"), PathBuf::from)
}

fn summary(body: &str) -> Result<()> {
    if let Some(path) = env::var_os("GITHUB_STEP_SUMMARY") {
        writeln!(
            OpenOptions::new().create(true).append(true).open(path)?,
            "{body}"
        )?;
    } else {
        println!("{}", body.split("<details>").next().unwrap_or_default());
    }
    Ok(())
}

/// Publish bounded result lines and fail whenever any required observation is absent.
pub fn publish() -> Result<()> {
    let input = read(Path::new("tests/performance/baselines.json"))
        .and_then(|baselines| report(&root(), &baselines));
    let rows = match input {
        Ok(rows) => rows,
        Err(error) => {
            summary(
                "## Scrinium Bib performance\n\n**error** / missing_or_invalid_run. Check setup and the selected suite. No measurements accepted.",
            )?;
            return Err(error);
        }
    };
    summary(&render(&rows)?)?;
    for row in &rows {
        if row["status"] == "warn" {
            println!("::warning::{} {}", cell(&row["case"]), cell(&row["reason"]));
        }
        println!("{}", compact(row, rows.len())?);
    }
    if rows
        .iter()
        .any(|row| !matches!(row["status"].as_str(), Some("pass" | "warn")))
    {
        return Err("required measurement failed or missing".into());
    }
    Ok(())
}
fn cpu_model() -> Option<String> {
    fs::read_to_string("/proc/cpuinfo")
        .ok()?
        .lines()
        .find_map(|line| {
            let (field, name) = line.split_once(':')?;
            (field.trim() == "model name").then(|| name.trim().to_owned())
        })
}

fn budget(suite: &str) -> Result<Duration> {
    let (seconds, minutes) = match suite {
        "quick" => (270, 28),
        "weekly" => (10020, 230),
        "soak" => (7800, 85),
        _ => (2580, 85),
    };
    let limit = Duration::from_secs(seconds);
    if let Ok(start) = env::var("SCRINIUM_PERF_STARTED_UTC") {
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)?
            .saturating_sub(Duration::from_secs(start.parse()?));
        return Ok(limit.min(Duration::from_secs(minutes * 60).saturating_sub(elapsed)));
    }
    Ok(limit)
}

/// Run all workload IDs serially and preserve partial failures for reporting.
pub fn measure(suite: &str, selection: &str, workspace: PathBuf, desktop: PathBuf) -> Result<()> {
    let cases = plan::cases(suite, selection)?;
    let root = root();
    fs::create_dir_all(&root)?;
    let directory = tempfile::Builder::new()
        .prefix("run-")
        .tempdir_in(&root)?
        .keep();
    let run = directory
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("invalid run directory")?;
    let runner = if env::var("GITHUB_ACTIONS").as_deref() == Ok("true") {
        "ubuntu-24.04"
    } else {
        "local"
    };
    let mut manifest = json!({"schema_version":1, "measurement_version":plan::MEASUREMENT_VERSION, "suite":suite, "run":run});
    manifest["run_id"] = env::var("GITHUB_RUN_ID")
        .unwrap_or_else(|_| run.into())
        .into();
    manifest["attempt"] = env::var("GITHUB_RUN_ATTEMPT")
        .unwrap_or_else(|_| "1".into())
        .into();
    manifest["commit"] = env::var("SCRINIUM_PERF_COMMIT").ok().into();
    manifest["timestamp"] = env::var("SCRINIUM_PERF_TIMESTAMP")?.into();
    manifest["platform"] = env::var("SCRINIUM_PERF_PLATFORM")?.into();
    manifest["cpu"] = cpu_model().into();
    manifest["image"] = env::var("ImageVersion").ok().into();
    manifest["rustc"] = env::var("SCRINIUM_PERF_RUSTC").ok().into();
    manifest["runner"] = runner.into();
    manifest["cases"] = json!(cases);
    manifest["selection"] = selection.into();
    write(&directory.join("manifest.json"), &manifest)?;
    write(&root.join("latest.json"), &json!({"run":run}))?;
    let (cycles, idle) = plan::repetitions(suite);
    let workloads = Workloads {
        root: workspace,
        desktop,
        deadline: Instant::now() + budget(suite)?,
    };
    for case in cases {
        println!("Measuring {case}");
        let start = Instant::now();
        let data = match workloads.measure(case, cycles, idle) {
            Ok(data) => data,
            Err(error) => {
                let (status, reason) = match error.to_string().as_str() {
                    "operation_failed" => ("fail", "operation_failed"),
                    "time_limit" => ("error", "time_limit"),
                    "command_error" => ("error", "command_error"),
                    _ => ("error", "invalid_measurement"),
                };
                json!({"error":status,"reason":reason})
            }
        };
        let elapsed = start.elapsed().as_secs_f64();
        write(
            &directory.join(format!("{case}.json")),
            &json!({"run":run,"case":case,"elapsed_s":elapsed,"data":data}),
        )?;
    }
    if env::var("SCRINIUM_PERF_DEFER_REPORT").as_deref() == Ok("1") {
        return Ok(());
    }
    publish()
}

#[cfg(test)]
mod tests;
