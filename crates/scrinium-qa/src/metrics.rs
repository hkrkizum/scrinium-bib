//! Sample distributions, post-warmup memory behavior and review thresholds.
use crate::{baseline::valid, error::Result};
use serde_json::{Value, json};

fn numbers(values: &Value) -> Result<Vec<f64>> {
    values
        .as_array()
        .ok_or("missing samples")?
        .iter()
        .map(|v| {
            v.as_f64()
                .filter(|n| n.is_finite() && *n >= 0.0)
                .ok_or_else(|| "invalid sample".into())
        })
        .collect()
}

fn median(values: &[f64]) -> Result<f64> {
    if values.is_empty() {
        return Err("no samples".into());
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        Ok(sorted[middle - 1].midpoint(sorted[middle]))
    } else {
        Ok(sorted[middle])
    }
}

/// Report the median and nearest-rank upper percentile for nonnegative samples.
pub fn distribution(samples: &Value) -> Result<Value> {
    let mut values = numbers(samples)?;
    let center = median(&values)?;
    values.sort_by(f64::total_cmp);
    let count = values.len();
    Ok(
        json!({"n":count,"median_ms":center,"p95_ms":values[(count*95).div_ceil(100)-1],"p95_reference_only":count<30}),
    )
}

pub(crate) fn comparison(observed: f64, conditions: &Value, base: &Value) -> Result<Value> {
    let reference = numbers(&base["medians_ms"])
        .ok()
        .and_then(|values| median(&values).ok());
    let mut result = json!({"status":"not_comparable","baseline_ms":reference});
    if let Some(center) = reference
        && center > 0.0
        && base["medians_ms"].as_array().is_some_and(|v| v.len() >= 5)
        && base["conditions"] == *conditions
    {
        let absolute = base["absolute_ms"].as_f64().unwrap_or(5.0);
        let relative = base["relative"].as_f64().unwrap_or(0.2);
        let delta = observed - center;
        result["delta_ms"] = json!((delta * 10000.0).round_ties_even() / 10000.0);
        result["status"] = json!(if delta > absolute && delta > center * relative {
            "warn"
        } else {
            "ok"
        });
    }
    Ok(result)
}

/// Evaluate the observed application memory and remaining child process counts after close.
pub fn retention(samples: &Value, children: &Value) -> Result<Value> {
    let retained = children.as_array().is_some_and(|children| {
        children
            .iter()
            .any(|n| n.as_f64().is_some_and(|n| n != 0.0))
    });
    let incomplete = json!({"pattern":"insufficient","children_after_close":retained});
    let Ok(samples) = numbers(samples) else {
        return Ok(incomplete);
    };
    let n = samples.len();
    if n < 16 {
        return Ok(incomplete);
    }
    let mut blocks = [0.0; 3];
    for (index, block) in blocks.iter_mut().enumerate() {
        *block = median(&samples[n * (index + 1) / 4..n * (index + 2) / 4])?;
    }
    let [a, b, c] = blocks;
    let pattern = if a.max(b).max(c) - a.min(b).min(c) <= 2.0 {
        "stable"
    } else if a < b && b < c {
        "growing"
    } else {
        "variable"
    };
    let rounded = |n: f64| (n * 100.0).round_ties_even() / 100.0;
    Ok(
        json!({"pattern":pattern,"children_after_close":retained,"post_warmup_medians_mib":blocks.map(rounded),"tail_drift_mib":rounded(c-a)}),
    )
}

pub(crate) fn evaluate(data: &Value, cycles: usize) -> Result<Value> {
    let resources = &data["resources"];
    let samples = &data["app_after_each_close_mib"];
    let children = &data["children_after_each_close"];
    let mut memory = retention(samples, children)?;
    memory["metric"] = json!("app_rss_anon");
    memory["live_heap_bytes"] = Value::Null;
    let keys = ["remaining_subscriptions", "owned_workers_after_deadline"];
    let (status, reason) = if data["correct"] == false {
        ("fail", "unexpected_result")
    } else if keys
        .iter()
        .any(|key| resources[*key].as_f64().is_some_and(|v| v != 0.0))
    {
        ("fail", "resource_after_deadline")
    } else if data["cycles_completed"] != cycles
        || [samples, children].iter().any(|series| {
            series
                .as_array()
                .is_none_or(|rows| rows.len() != cycles || !rows.iter().all(valid))
        })
        || keys.iter().any(|key| resources[*key].as_f64() != Some(0.0))
    {
        ("error", "incomplete_observation")
    } else if cycles >= 16 && memory["pattern"] == "insufficient" {
        ("error", "missing_memory")
    } else if memory["pattern"] == "growing" || memory["children_after_close"] == true {
        ("warn", "investigate_retention")
    } else {
        ("pass", "lifecycle_verified")
    };
    Ok(json!({"status":status,"reason":reason,"memory":memory,"resources":resources}))
}

#[cfg(test)]
mod tests;
