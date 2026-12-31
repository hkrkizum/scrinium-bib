mod support;
use reference_application::Library;
use reference_storage::SqliteStore;
use support::{TestResult, fixtures};

#[test]
fn portable_identity_review_reads_active_records_without_opening_a_writer() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let [fixture, _, _] = fixtures()?;
    assert!(!fixture.id.is_empty());
    let mut work = fixture.bibliography();
    work.doi = Some("10.1234/example".into());
    work.pmid = Some("12345".into());
    let keep = library.register("Keep", &work)?;
    let old = library.register("Old", &work)?;
    library.move_to_trash(&[old])?;
    let record = library.detail(keep)?.ok_or("missing work")?;
    let public_id = record.citation_key.public_id().ok_or("missing public ID")?;
    let conn = rusqlite::Connection::open(&db)?;
    conn.execute_batch("BEGIN IMMEDIATE; UPDATE works SET title='uncommitted'")?;
    let mut found = vec![];
    SqliteStore::visit_identities(&db, |id, key, title, doi, pmid| {
        assert_eq!(key, public_id);
        assert_eq!(title, work.title);
        assert_eq!(doi, Some("10.1234/example"));
        assert_eq!(pmid, Some("12345"));
        found.push(id);
    })?;
    assert_eq!(found, [keep]);
    let missing = dir.path().join("missing");
    assert!(SqliteStore::visit_identities(&missing, |_, _, _, _, _| {}).is_err());
    assert!(!missing.exists());
    Ok(())
}
