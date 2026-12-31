mod support;

use reference_application::{ReferenceStore, TrashStore};
use reference_domain::{Author, CitationKey, MetadataField, ReferenceId};
use reference_storage::SqliteStore;
use support::{TestResult, fixtures};

#[test]
fn selection_reads_complete_active_records_in_order_from_one_snapshot() -> TestResult {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("selection.sqlite3");
    assert!(SqliteStore::read_selection(&path, &[]).is_err());
    assert!(SqliteStore::read_available(&path, &[]).is_err());
    assert!(!path.exists());
    let mut db = SqliteStore::open(&path)?;
    let [first, second, _] = fixtures()?;
    let mut work = first.bibliography();
    work.authors
        .push(Author::Organization("Fictional Archive".into()));
    work.metadata.push(MetadataField {
        name: "affiliation".into(),
        value: "Imaginary Library".into(),
        author: Some(1),
    });
    work.pmid = Some("000042".into());
    work.abstract_text = Some("Fictional summary".into());
    let key = CitationKey::new(first.id).ok_or("key")?;
    let a = db.insert(&key, &work)?.ok_or("duplicate")?;
    let b = db
        .insert(
            &CitationKey::new(&second.id).ok_or("key")?,
            &second.bibliography(),
        )?
        .ok_or("duplicate")?;
    assert!(db.selected_references(&[])?.is_empty());
    assert!(db.selected_references(&[a, ReferenceId(-1)]).is_err());
    let writer = rusqlite::Connection::open(&path)?;
    writer.execute_batch("BEGIN IMMEDIATE; UPDATE works SET title='Uncommitted';")?;
    let selected = db.selected_references(&[b, a, b, a])?;
    assert_eq!(SqliteStore::read_selection(&path, &[b, a, b, a])?, selected);
    assert_eq!(
        SqliteStore::read_available(&path, &[b, a, ReferenceId(100), b, a])?,
        selected
    );
    assert_eq!(selected.len(), 4);
    assert_eq!(selected[0].bibliography, second.bibliography());
    assert_eq!(selected[1].bibliography, work);
    assert_eq!(selected[1].citation_key.as_str(), key.as_str());
    let first_id = selected[1]
        .citation_key
        .public_id()
        .ok_or("missing public ID")?;
    assert!(reference_domain::citation_token(first_id).is_some());
    assert_ne!(selected[0].citation_key.public_id(), Some(first_id));
    assert_eq!(selected[0], selected[2]);
    assert_eq!(selected[1], selected[3]);
    writer.execute_batch("ROLLBACK")?;
    db.move_to_trash(&[b])?;
    assert!(db.selected_references(&[a, b]).is_err());
    assert!(SqliteStore::read_selection(&path, &[a, b]).is_err());
    assert_eq!(
        SqliteStore::read_available(&path, &[b, a, b])?,
        selected[1..2]
    );
    Ok(())
}

#[test]
fn large_selections_preserve_order_and_reject_a_stale_tail() -> TestResult {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("selection.sqlite3");
    let db = SqliteStore::open(&path)?;
    let writer = rusqlite::Connection::open(&path)?;
    writer.execute_batch(
        "WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<1001)
         INSERT INTO works(id,citation_key,kind,title)
         SELECT n,'T'||n,'book','Archive '||n FROM seq;",
    )?;
    let mut ids = (1..=1001).rev().map(ReferenceId).collect::<Vec<_>>();
    let records = db.selected_references(&ids)?;
    assert!(records.iter().map(|r| r.id).eq(ids.iter().copied()));
    ids.push(ReferenceId(1002));
    assert!(db.selected_references(&ids).is_err());
    ids.insert(0, ReferenceId(1003));
    ids.insert(500, ReferenceId(1004));
    assert_eq!(SqliteStore::read_available(&path, &ids)?, records);
    Ok(())
}
