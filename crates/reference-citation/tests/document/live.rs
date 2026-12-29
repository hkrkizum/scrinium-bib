//! Writer must retain CSL semantics across serialized document snapshots.
use super::writer as samples;
use reference_citation::writer::{Record, render};
use reference_domain::MetadataField;
use samples::{TestResult, works};
use serde_json::{Value, json};

fn body(runs: &Value) -> String {
    runs.as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r["text"].as_str())
        .collect()
}

#[test]
fn style_switch_group_local_pages_and_emphasis_survive_a_round_trip() -> TestResult {
    let rows = works()?
        .iter()
        .take(2)
        .map(Record::from)
        .collect::<Vec<_>>();
    let sources: Vec<Record> = serde_json::from_slice(&serde_json::to_vec(&rows)?)?;
    let mut sites = json!([
        {"id":3,"items":[{"id":1,"page":"12"},{"id":2,"page":""}]},
        {"id":1,"items":[{"id":1,"page":"56"}]}
    ]);
    let apa = render("apa", &sources, serde_json::from_value(sites.clone())?)?;
    let cites = &apa["citations"];
    assert!(body(&cites[0]).contains("12") && !body(&cites[0]).contains("56"));
    assert!(body(&cites[1]).contains("56") && !body(&cites[1]).contains("12"));
    assert!(body(&apa["bibliography"]).contains("2024a"));
    assert!(body(&apa["bibliography"]).contains("2024b"));
    assert!(
        apa["bibliography"]
            .as_array()
            .is_some_and(|runs| runs.iter().any(|r| r["italic"] == true))
    );
    assert!(render("nlm", &sources, serde_json::from_value(sites.clone())?).is_err());
    sites[0]["items"][0]["page"] = json!("");
    sites[1]["items"][0]["page"] = json!("");
    let ama = render("ama", &sources, serde_json::from_value(sites.clone())?)?;
    assert_eq!(ama["citations"][1][0]["superscript"], true);
    let nlm = render("nlm", &sources, serde_json::from_value(sites.clone())?)?;
    assert_eq!(body(&nlm["citations"][1]), "(1)");
    assert_eq!(body(&nlm["bibliography"]).lines().count(), 2);
    assert!(render("missing", &sources, serde_json::from_value(sites)?).is_err());
    Ok(())
}

#[test]
fn portable_records_exclude_private_fields_and_local_links() -> TestResult {
    let mut sources = works()?;
    let work = &mut sources[0];
    work.bibliography.abstract_text = Some("PRIVATE".into());
    for (name, value) in [
        ("private-notes", "PRIVATE"),
        ("url", "file:///PRIVATE"),
        ("volume", "Vol42"),
    ] {
        work.bibliography.metadata.push(MetadataField {
            name: name.into(),
            value: value.into(),
            author: None,
        });
    }
    let stored = serde_json::to_string(&Record::from(&*work))?;
    assert!(!stored.contains("PRIVATE"));
    assert!(stored.contains("Vol42"));
    Ok(())
}
