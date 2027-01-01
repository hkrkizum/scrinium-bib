use super::*;

#[test]
fn retention_distinguishes_growth_variable_and_insufficient_samples() -> Result<()> {
    for (middle, last, expected) in [
        (1.0, 2.0, "stable"),
        (1.0, 2.1, "growing"),
        (3.0, 1.0, "variable"),
    ] {
        let mut samples = vec![0.0; 8];
        samples.extend([middle; 4]);
        samples.extend([last; 4]);
        assert_eq!(retention(&json!(samples), &json!([]))?["pattern"], expected);
    }
    let mut warmup = vec![10, 80, 160, 240];
    warmup.extend([240; 12]);
    assert_eq!(retention(&json!(warmup), &json!([]))?["pattern"], "stable");
    assert_eq!(
        retention(&json!(vec![0; 15]), &json!([1]))?,
        json!({"pattern":"insufficient","children_after_close":true})
    );
    let mut missing = json!(vec![1; 16]);
    missing[0] = Value::Null;
    assert_eq!(retention(&missing, &json!([]))?["pattern"], "insufficient");
    Ok(())
}

#[test]
fn nearest_rank_excludes_missing_samples_and_marks_small_populations() -> Result<()> {
    let values = json!((1..=30).rev().collect::<Vec<i32>>());
    let stats = distribution(&values)?;
    assert_eq!(stats["n"], 30);
    assert_eq!(stats["p95_ms"], 29.0);
    assert_eq!(stats["median_ms"], 15.5);
    assert_eq!(stats["p95_reference_only"], false);
    assert_eq!(
        distribution(&json!(vec![7; 29]))?["p95_reference_only"],
        true
    );
    for invalid in [
        json!([]),
        json!([null]),
        json!([-1]),
        json!([true]),
        json!([1, "2"]),
    ] {
        assert!(distribution(&invalid).is_err());
    }
    Ok(())
}

#[test]
fn threshold_requires_compatible_conditions_and_both_delta_bounds() -> Result<()> {
    let key = json!({"profile":"debug"});
    let base = json!({"conditions":key,"medians_ms":[20,20,20,20,20]});
    for candidate in [
        Value::Null,
        json!({}),
        json!({"conditions":{},"medians_ms":[20,20,20,20,20]}),
        json!({"conditions":key,"medians_ms":[0,0,0,0,0]}),
        json!({"conditions":key,"medians_ms":[10,10,10,10]}),
    ] {
        assert_eq!(
            comparison(30.0, &key, &candidate)?["status"],
            "not_comparable"
        );
    }
    for (observed, status) in [(25.0, "ok"), (25.01, "warn"), (24.0, "ok")] {
        assert_eq!(comparison(observed, &key, &base)?["status"], status);
    }
    assert_eq!(
        comparison(
            120.0,
            &key,
            &json!({"conditions":key,"medians_ms":[100,100,100,100,100]})
        )?["status"],
        "ok"
    );
    Ok(())
}

#[test]
fn correctness_and_ownership_violations_override_warnings() -> Result<()> {
    let data = json!({
        "cycles_completed":16,
        "app_after_each_close_mib":(0..16).collect::<Vec<_>>(),
        "children_after_each_close":vec![0;16],
        "resources":{"remaining_subscriptions":0,"owned_workers_after_deadline":0},
    });
    assert_eq!(evaluate(&data, 16)?["status"], "warn");
    for key in ["remaining_subscriptions", "owned_workers_after_deadline"] {
        let mut bad = data.clone();
        bad["resources"][key] = json!(1);
        assert_eq!(evaluate(&bad, 16)?["status"], "fail");
    }
    for (key, value) in [
        ("cycles_completed", json!(0)),
        ("resources", json!({})),
        ("app_after_each_close_mib", json!([null])),
    ] {
        let mut bad = data.clone();
        bad[key] = value;
        assert_eq!(evaluate(&bad, 16)?["status"], "error");
    }
    let mut bad = data;
    bad["correct"] = json!(false);
    assert_eq!(evaluate(&bad, 16)?["status"], "fail");
    Ok(())
}

#[test]
fn legacy_thresholds_do_not_judge_the_rust_driver() -> Result<()> {
    let prior = json!({"measurement_version":1, "cpu":"test"});
    let current = json!({"measurement_version":2, "cpu":"test"});
    let reviewed = json!({"conditions":prior,"medians_ms":[5,5,5,5,5]});
    assert_eq!(comparison(100.0, &prior, &reviewed)?["status"], "warn");
    assert_eq!(
        comparison(100.0, &current, &reviewed)?["status"],
        "not_comparable"
    );
    Ok(())
}
