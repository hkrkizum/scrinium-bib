use super::*;

#[test]
fn query_is_read_only_and_binding_refuses_stale_or_swapped_records()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("db.sqlite3");
    sample(&path)?;
    assert!(sample(&path).is_err());
    let found = respond(&path, json!({"op":"search","query":"Alpha"}))?;
    assert_eq!(found["total"], 1);
    assert!(SqliteStore::word_identity(&path).is_err());
    let mut verify =
        json!({"op":"verify","token":found["token"],"library":"","works":found["works"]});
    let mut bad = verify.clone();
    bad["works"][0]["title"] = json!("Changed");
    assert!(respond(&path, bad).is_err());
    assert!(SqliteStore::word_identity(&path).is_err());
    let identity = respond(&path, verify.clone())?;
    assert_eq!(identity["library"], SqliteStore::word_identity(&path)?);
    verify["library"] = json!("foreign");
    assert!(respond(&path, verify).is_err());
    let missing = root.path().join("missing");
    let result = respond(
        &missing,
        json!({"op":"render","style":"nlm","sources":found["works"],"sites":[{"id":1,"items":[{"id":1,"page":""}]}]}),
    )?;
    let text: String = result["citations"][0]
        .as_array()
        .ok_or("missing runs")?
        .iter()
        .filter_map(|r| r["text"].as_str())
        .collect();
    assert_eq!(text, "(1)");
    assert!(!missing.exists());
    Ok(())
}

#[test]
fn compare_project_membership_and_incomplete_snapshots_without_paths()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("works.sqlite3");
    sample(&db)?;
    let library = SqliteStore::bind_word(&db)?;
    let catalog: crate::styles::projects::Catalog = serde_json::from_value(json!({
        "projects":[{"name":"Study","path":"/PRIVATE/refs.json","format":"csl_json",
        "ids":[2,4],"keys":["B","D"],"digest":"ignored"}],"active":"Study"
    }))?;
    let mut rows = respond(&db, json!({"op":"search","query":""}))?["works"].clone();
    rows[0]["title"] = json!("Old title");
    let mut third = rows[0].clone();
    third["id"] = json!(3);
    rows.as_array_mut().ok_or("records")?.push(third);
    let works: Vec<Record> = serde_json::from_value(rows)?;
    assert!(compare(&db, "another", &works, &catalog).is_err());
    let report = compare(&db, &library, &works, &catalog)?;
    assert!(!report.to_string().contains("PRIVATE"));
    assert_eq!(report["missing"], json!([3]));
    assert_eq!(report["changed"].as_array().ok_or("changed")?.len(), 1);
    assert_eq!(
        report["projects"][0],
        json!({"name":"Study","outside":[1,3],"unused":1,"matched":1})
    );
    Ok(())
}
