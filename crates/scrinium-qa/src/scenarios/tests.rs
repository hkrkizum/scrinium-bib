use super::*;

fn series_output(count: usize) -> String {
    let mut output =
        "works=1000 seed=17 samples=30 page=50 profile=standard\nseed_ms=1.2\nbuild_index_ms=2\n"
            .to_string();
    let mut names = vec![
        "page_first".to_string(),
        "edit_and_search".into(),
        "detail".into(),
        "order_year_asc".into(),
    ];
    names.extend((0..90).map(|n| format!("probe_{n}")));
    for name in names {
        let row = json!({"metric":name,"rows":1,"first_ms":151,"samples_ms":vec![5;count]});
        output.push_str(&format!("PERF_SERIES {row}\n"));
    }
    output
}

#[test]
fn cold_samples_are_separate_and_all_workloads_required() -> Result<()> {
    let output = series_output(30);
    let data = series(&output, 1000, "standard")?;
    assert_eq!(data["first_ms"]["detail"], 151);
    assert_eq!(data["samples_ms"]["detail"], json!(vec![5; 30]));
    assert!(series(&series_output(29), 1000, "standard").is_err());
    assert!(series(&output, 10000, "standard").is_err());
    let truncated = output.lines().take(96).collect::<Vec<_>>().join("\n");
    assert!(series(&truncated, 1000, "standard").is_err());
    assert!(styles("NLM 1 first 1 1 2 0 0 0 0").is_err());
    assert!(marker("PERF_Q02 {}\nPERF_Q02 {}", "Q02").is_err());
    assert_eq!(marker("header\nPERF_Q02 {}\nfooter", "Q02")?, json!({}));
    Ok(())
}

#[test]
fn soak_requires_a_continuous_two_hour_trace_with_one_application_and_all_operations() -> Result<()>
{
    let rows = (0_i64..=720)
        .map(|n| {
            json!({
                "elapsed_seconds":n*10,"operations":((n-65)/30).clamp(0,18),
                "phase":if n<90 {"initial"} else if n<630 {"exercise"} else {"final"},
                "pid":123,"birth":44,"anon_bytes":432,"fd":4,"threads":2,
                "rss_bytes":621,"descendants":0,"cpu_seconds":n
            })
        })
        .collect::<Vec<_>>();
    let data = json!({"soak_samples":rows,"duration_seconds":7200,"cycles_completed":18});
    assert_eq!(soak(&data)?["samples"], 721);
    for (position, key, change) in [
        (720, "birth", json!(99)),
        (720, "operations", json!(19)),
        (110, "phase", json!("final")),
        (35, "elapsed_seconds", json!(600)),
        (90, "fd", Value::Null),
        (0, "operations", json!(1)),
    ] {
        let mut broken = data.clone();
        broken["soak_samples"][position][key] = change;
        assert!(soak(&broken).is_err(), "{position} {key}");
    }
    let mut broken = data;
    broken["soak_samples"]
        .as_array_mut()
        .ok_or("missing trace")?
        .pop();
    assert!(soak(&broken).is_err());
    Ok(())
}
