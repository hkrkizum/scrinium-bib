use super::*;

#[test]
fn malformed_or_partial_stress_and_heap_results_never_pass() -> Result<()> {
    assert!(checks("S01", &json!({"checks":5}), 0).is_err());
    let mut data = json!({"allocation":{
        "before_bytes":0,"after_bytes":10,"before_blocks":0,"after_blocks":1,
        "allocations":5,"overflow":0,"peak_bytes":100,"allocated_bytes":180,
        "top":[{"offset":113}]
    }});
    assert_eq!(checks("A01", &data, 0)?["status"], "pass");
    for (key, value) in [
        ("overflow", json!(1)),
        ("top", json!([])),
        ("peak_bytes", json!(0)),
        ("after_bytes", json!(101)),
    ] {
        let mut broken = data.clone();
        broken["allocation"][key] = value;
        assert!(checks("A01", &broken, 0).is_err());
    }
    data["correct"] = json!(false);
    assert_eq!(checks("A01", &data, 0)?["status"], "fail");
    Ok(())
}

#[test]
fn stage_coverage_is_required_and_corrupt_measurements_cannot_reuse_previous_success() -> Result<()>
{
    let root = tempfile::tempdir()?;
    let output = root.path();
    assert!(report(output, &json!({})).is_err());
    let manifest = json!({
        "schema_version":1,"measurement_version":1,"run":"run-test","selection":"L03",
        "suite":"quick","cpu":"test","platform":"Linux-x86_64","runner":"local",
        "cases":["L01","L02","L03"]
    });
    let data = json!({
        "cycles_completed":4,"first":{"anon_bytes":1048576},"steady":{"anon_bytes":2097152},
        "after_idle":{"anon_bytes":3145728,"peak_sampled_anon_bytes":5242880},
        "app_after_each_close_mib":[1,1,1,1],"children_after_each_close":[0,0,0,0],
        "resources":{"owned_workers_after_deadline":0,"remaining_subscriptions":0},
        "samples_ms":{"ui":vec![3;100000]}
    });
    let mut missing = data.clone();
    missing["after_idle"] = Value::Null;
    assert!(checks("L01", &missing, 4).is_err());
    let directory = output.join("run-test");
    std::fs::create_dir(&directory)?;
    write(&output.join("latest.json"), &json!({"run":"run-test"}))?;
    write(&directory.join("manifest.json"), &manifest)?;
    for case in ["L01", "L02", "L03"] {
        write(
            &directory.join(format!("{case}.json")),
            &json!({"run":"run-test","case":case,"elapsed_s":1,"data":data}),
        )?;
    }
    let rows = report(output, &json!({}))?;
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| r["status"] == "pass"));
    assert!(render(&rows)?.contains("1.0 / 2.0 / 5.0 / 3.0"));
    for row in rows {
        assert!(compact(&row, 3)?.len() <= 130000 / 3);
    }
    std::fs::write(directory.join("L01.json"), "{")?;
    write(
        &directory.join("L02.json"),
        &json!({"run":"run-test","case":"L02","elapsed_s":1,"data":{"correct":false}}),
    )?;
    std::fs::remove_file(directory.join("L03.json"))?;
    let partial = report(output, &json!({}))?;
    assert_eq!(partial[0]["reason"], "invalid_measurement");
    assert_eq!(partial[1]["reason"], "unexpected_result");
    assert_eq!(partial[2]["reason"], "missing_measurement");
    Ok(())
}
