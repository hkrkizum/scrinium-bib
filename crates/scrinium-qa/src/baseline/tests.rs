use super::*;
use crate::{error::Result, plan};
use serde_json::{Value, json};

fn sample(id: u64, cpu: &str) -> Result<(Value, Vec<Value>)> {
    let sha = "a".repeat(64);
    let commit = json!({
        "id": id, "run_attempt": 1, "head_sha": sha, "head_branch": "main",
        "html_url": format!("https://github.com/hkrkizum/scrinium-bib/actions/runs/{id}"),
        "path": ".github/workflows/performance.yml", "event": "workflow_dispatch",
        "status": "completed", "conclusion": "success",
        "head_repository": {"full_name": "hkrkizum/scrinium-bib"},
    });
    let manifest = json!({
        "schema_version": 1, "measurement_version": 1, "commit": sha, "suite": "standard",
        "run_id": id.to_string(), "attempt": "1", "runner": "ubuntu-24.04", "image": "v7",
        "cpu": cpu, "platform": "Linux-x86_64", "cases": plan::cases("standard", "L03")?,
        "status": "pass", "timings": {"step": {"median_ms": id, "n": 5}}
    });
    let mut rows = vec![];
    for case in plan::cases("standard", "L03")? {
        let mut row = manifest.clone();
        let values = plan::conditions(&manifest, case)?;
        row.as_object_mut()
            .ok_or("missing manifest")?
            .extend(values);
        rows.push(row);
    }
    Ok((commit, rows))
}

fn verified(id: u64, cpu: &str) -> Result<Run> {
    let (meta, rows) = sample(id, cpu)?;
    verify(id, &meta, rows)
}

#[test]
fn log_prefixes_and_provenance_are_strict() -> Result<()> {
    let (meta, rows) = sample(1, "test")?;
    let mut text = String::from("step echo PERF_RESULT ignored\n");
    for row in &rows {
        text.push_str(&format!(
            "Performance\tReport\t2027-01-01T00:00:00.000Z PERF_RESULT {row}\n"
        ));
    }
    assert_eq!(evidence(text.as_bytes())?, rows);
    assert!(evidence("PERF_RESULT {broken}".as_bytes()).is_err());
    verify(1, &meta, rows.clone())?;
    let mut schedule = meta.clone();
    schedule["event"] = json!("schedule");
    verify(1, &schedule, rows.clone())?;
    for (key, value) in [
        ("head_branch", json!("feat/change")),
        ("conclusion", json!("failure")),
        ("event", json!("pull_request")),
        ("path", json!("demo.yml")),
        ("run_attempt", json!(2)),
        ("head_sha", json!("b".repeat(40))),
        ("id", json!(9)),
        ("head_repository", json!({"full_name":"fork/scrinium-bib"})),
    ] {
        let mut bad = meta.clone();
        bad[key] = value;
        assert!(verify(1, &bad, rows.clone()).is_err(), "{key}");
    }
    Ok(())
}

#[test]
fn missing_duplicate_changed_and_truncated_measurements_are_rejected() -> Result<()> {
    let (meta, rows) = sample(1, "test")?;
    let mut partial = rows.clone();
    partial.pop();
    assert!(verify(1, &meta, partial).is_err());
    let mut duplicate = rows.clone();
    duplicate.push(rows.first().ok_or("missing first row")?.clone());
    assert!(verify(1, &meta, duplicate).is_err());
    for (key, value) in [
        ("total_metrics", json!(2)),
        ("cycles", json!(4)),
        ("workers", json!(2)),
        ("fixture", json!("other")),
        ("status", json!("fail")),
        ("cpu", Value::Null),
        ("measurement_version", json!(2)),
        ("attempt", json!("9")),
        ("cases", json!([])),
        ("timings", json!({"step": {"n": 1, "median_ms": null}})),
        ("timings", json!({"step": {"n": 0, "median_ms": 1}})),
    ] {
        let mut bad = rows.clone();
        bad.first_mut().ok_or("missing first row")?[key] = value;
        assert!(verify(1, &meta, bad).is_err(), "{key}");
    }
    Ok(())
}

#[test]
fn five_distinct_sources_required_and_warning_rows_stay_out() -> Result<()> {
    let mut runs = (1..=4)
        .map(|id| verified(id, "test"))
        .collect::<Result<Vec<_>>>()?;
    assert!(collect(&runs, false, None).is_err());
    runs.push(verified(1, "test")?);
    assert!(collect(&runs, true, None).is_err());
    runs.pop();
    let (meta, mut rows) = sample(5, "test")?;
    rows[0]["status"] = json!("warn");
    rows[1]["timings"]["step"]["median_ms"] = json!(0);
    rows[2]["timings"] = json!({});
    runs.push(verify(5, &meta, rows)?);
    let counts = collect(&runs, true, None)?;
    for case in ["L01", "L02", "L03"] {
        assert_eq!(
            counts["test"][case]["step"],
            json!({"accepted":4,"remaining":1})
        );
    }
    let output = collect(&runs, false, None)?;
    assert!(output.get("L01").is_none());
    assert_eq!(output["Q02"]["step"]["medians_ms"], json!([1, 2, 3, 4, 5]));
    assert_eq!(
        output["Q02"]["step"]["sources"][0]["url"],
        "https://github.com/hkrkizum/scrinium-bib/actions/runs/1"
    );
    Ok(())
}

#[test]
fn progress_groups_hardware_and_rejects_mixed_candidates() -> Result<()> {
    let mut runs = (1..=5)
        .map(|id| verified(id, "test"))
        .collect::<Result<Vec<_>>>()?;
    runs.push(verified(6, "other")?);
    let report = collect(&runs, true, None)?;
    assert_eq!(report["test"]["Q01"]["step"]["remaining"], 0);
    assert_eq!(report["other"]["Q01"]["step"]["remaining"], 4);
    assert!(collect(&runs, false, None).is_err());
    assert!(collect(&runs, true, Some("missing")).is_err());
    assert!(collect(&runs, false, Some("test")).is_ok());
    Ok(())
}

#[test]
fn reviewed_baselines_must_have_distinct_public_run_sources_and_valid_conditions() -> Result<()> {
    let sources = (1..=5)
        .map(|id| {
            json!({
                "commit":"a".repeat(40),
                "url":format!("https://github.com/hkrkizum/scrinium-bib/actions/runs/{id}")
            })
        })
        .collect::<Vec<_>>();
    let base = json!({
        "conditions":{"case":"Q02","runner":"ubuntu-24.04","cpu":"test","measurement_version":1},
        "medians_ms":[30,30,30,30,30],"sources":sources
    });
    let data = json!({"Q02":{"scroll":base}});
    reviewed(&data)?;
    for cpu in [Value::Null, json!(" "), json!(1)] {
        let mut broken = data.clone();
        broken["Q02"]["scroll"]["conditions"]["cpu"] = cpu;
        assert!(reviewed(&broken).is_err());
    }
    for bad in [
        json!(sources.iter().take(4).collect::<Vec<_>>()),
        json!(vec![sources.first().ok_or("missing first source")?; 5]),
        json!(vec![json!({"url":"elsewhere","commit":"main"}); 5]),
    ] {
        let mut broken = data.clone();
        broken["Q02"]["scroll"]["sources"] = bad;
        assert!(reviewed(&broken).is_err());
    }
    Ok(())
}

#[test]
fn python_and_rust_measurements_are_independently_readable_but_never_combined() -> Result<()> {
    let mut rows = vec![];
    for id in 1..=5 {
        let (meta, mut evidence) = sample(id, "test")?;
        for row in &mut evidence {
            row["measurement_version"] = json!(2);
        }
        rows.push(verify(id, &meta, evidence)?);
    }
    let output = collect(&rows, false, None)?;
    assert_eq!(
        output["L01"]["step"]["conditions"]["measurement_version"],
        2
    );
    rows.push(verified(6, "test")?);
    assert!(collect(&rows, false, None).is_err());
    assert!(collect(&rows, true, None).is_err());
    let (meta, mut evidence) = sample(7, "test")?;
    for row in &mut evidence {
        row["measurement_version"] = json!(3);
    }
    assert!(verify(7, &meta, evidence).is_err());
    Ok(())
}
