//! Verify workload-specific output before comparing any timing samples.
use crate::{baseline::valid, error::Result, metrics::distribution};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(crate) fn marker(text: &str, case: &str) -> Result<Value> {
    let prefix = format!("PERF_{case} ");
    let mut rows = text.lines().filter_map(|line| line.strip_prefix(&prefix));
    let row = rows.next().ok_or("missing counters")?;
    if rows.next().is_some() {
        return Err("duplicate counters".into());
    }
    Ok(serde_json::from_str(row)?)
}

pub(crate) fn series(text: &str, count: usize, profile: &str) -> Result<Value> {
    let header = format!("works={count} seed=17 samples=30 page=50 profile={profile}");
    if !text.lines().any(|line| line == header) {
        return Err("incorrect fixture".into());
    }
    let mut first = json!({});
    let mut timings = json!({});
    let mut counts = json!({});
    let mut names = BTreeSet::new();
    for entry in text
        .lines()
        .filter_map(|line| line.strip_prefix("PERF_SERIES "))
    {
        let row: Value = serde_json::from_str(entry)?;
        let key = row["metric"].as_str().ok_or("missing metric")?;
        if !names.insert(key.to_owned())
            || distribution(&row["samples_ms"])?["n"]
                .as_u64()
                .is_none_or(|n| n < 30)
            || !valid(&row["first_ms"])
            || !valid(&row["rows"])
        {
            return Err("incomplete series".into());
        }
        first[key] = row["first_ms"].clone();
        timings[key] = row["samples_ms"].clone();
        counts[key] = row["rows"].clone();
    }
    let size = match profile {
        "standard" => 94,
        "rich" => 96,
        "skew" => 9,
        _ => return Err("unknown series".into()),
    };
    let (needed, prefix) = if profile == "skew" {
        (
            ["scan_and_first_pair", "dismiss_and_next_pair", "drop_scan"],
            "all_ids_",
        )
    } else {
        (["edit_and_search", "page_first", "detail"], "order_")
    };
    if names.len() != size
        || needed.iter().any(|key| !names.contains(*key))
        || !names.iter().any(|k| k.starts_with(prefix))
    {
        return Err("missing series".into());
    }
    for key in ["seed", "build_index"] {
        let prefix = format!("{key}_ms=");
        let measurement = text
            .lines()
            .find_map(|line| line.strip_prefix(&prefix))
            .and_then(|line| line.split_whitespace().next())
            .ok_or("missing index measurement")?
            .parse::<f64>()?;
        if !measurement.is_finite() || measurement < 0.0 {
            return Err("invalid index measurement".into());
        }
        first[key] = json!(measurement);
    }
    Ok(json!({"samples_ms":timings,"first_ms":first,"rows":counts}))
}

pub(crate) fn styles(text: &str) -> Result<Value> {
    let mut styles = json!({});
    for line in text
        .lines()
        .filter(|s| s.starts_with("APA ") || s.starts_with("NLM "))
    {
        let fields: Vec<_> = line.split_whitespace().collect();
        let [
            name,
            size,
            stage,
            read,
            render,
            total,
            start,
            after,
            peak,
            warnings,
        ] = fields.as_slice()
        else {
            return Err("invalid style row".into());
        };
        let key = format!("{name}.{size}.{stage}");
        if !matches!(*size, "1" | "10" | "100" | "1000")
            || !matches!(*stage, "first" | "repeat")
            || styles.get(&key).is_some()
        {
            return Err("invalid style fixture".into());
        }
        let timing = |value: &str| -> Result<f64> {
            let ms = value.parse::<f64>()?;
            if !ms.is_finite() || ms < 0.0 {
                return Err("invalid style measurement".into());
            }
            Ok(ms)
        };
        let mut entry = json!({
            "read_ms":timing(read)?, "render_ms":timing(render)?, "total_ms":timing(total)?
        });
        entry["warnings"] = warnings.parse::<u64>()?.into();
        entry["peak_kib"] = peak.parse::<u64>()?.into();
        entry["start_kib"] = start.parse::<u64>()?.into();
        entry["after_kib"] = after.parse::<u64>()?.into();
        styles[key] = entry;
    }
    if styles.as_object().is_none_or(|styles| styles.len() != 16) {
        return Err("missing citation result".into());
    }
    Ok(styles)
}

pub(crate) fn soak(data: &Value) -> Result<Value> {
    let rows = data["soak_samples"].as_array().ok_or("missing trace")?;
    let operations = data["cycles_completed"].as_u64().ok_or("missing cycles")?;
    if data["duration_seconds"].as_f64().is_none_or(|d| d < 7200.0)
        || operations < 18
        || rows.len() != 721
    {
        return Err("short soak".into());
    }
    let mut previous = 0.0;
    let mut completed = 0;
    let mut peak = 0_u64;
    for (i, row) in rows.iter().enumerate() {
        let elapsed = row["elapsed_seconds"]
            .as_f64()
            .ok_or("missing observation time")?;
        if (i == 0 && !(0.0..=12.0).contains(&elapsed))
            || (i == 720 && elapsed < 7188.0)
            || (i > 0 && (elapsed <= previous || elapsed > previous + 15.0))
        {
            return Err("invalid soak trace".into());
        }
        previous = elapsed;
        let phase = if elapsed < 900.0 {
            "initial"
        } else if elapsed < 6300.0 {
            "exercise"
        } else {
            "final"
        };
        for key in [
            "pid",
            "birth",
            "operations",
            "cpu_seconds",
            "rss_bytes",
            "anon_bytes",
            "threads",
            "fd",
            "descendants",
        ] {
            if !valid(&row[key]) {
                return Err("invalid soak observation".into());
            }
        }
        if row["pid"] != rows[0]["pid"] || row["birth"] != rows[0]["birth"] || row["phase"] != phase
        {
            return Err("application restarted or wrong phase".into());
        }
        let count = row["operations"].as_u64().ok_or("missing operations")?;
        if (i < 90 && count > 0) || (i >= 630 && count != operations) || count < completed {
            return Err("missing soak operation".into());
        }
        completed = count;
        peak = peak.max(
            row["anon_bytes"]
                .as_u64()
                .ok_or("invalid anonymous memory")?,
        );
    }
    for index in (90..630).step_by(30) {
        if rows[index + 30]["operations"].as_u64() <= rows[index]["operations"].as_u64() {
            return Err("missing soak operation".into());
        }
    }
    let delta = |later: usize, earlier: usize, key: &str| -> Result<f64> {
        Ok(rows[later][key].as_f64().ok_or("invalid counter")?
            - rows[earlier][key].as_f64().ok_or("invalid counter")?)
    };
    Ok(json!({
        "samples":rows.len(),"initial_idle_cpu_seconds":delta(89,0,"cpu_seconds")?,
        "final_idle_cpu_seconds":delta(720,630,"cpu_seconds")?,
        "early_idle_anon_bytes":rows[89]["anon_bytes"],"late_idle_anon_bytes":rows[720]["anon_bytes"],
        "fd_change":delta(720,89,"fd")?,"thread_change":delta(720,89,"threads")?,
        "peak_sampled_anon_bytes":peak
    }))
}

#[cfg(test)]
mod tests;
