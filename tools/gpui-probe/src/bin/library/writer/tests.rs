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
