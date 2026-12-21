mod support;

use reference_application::{ReferenceStore, TrashStore};
use reference_domain::{CitationKey, ReferenceId};
use reference_storage::{AttachmentMode, AttachmentRole, SqliteStore};
use std::{collections::BTreeSet, fs, path::Path};
use support::{TestResult, fixtures};

fn seeded(path: &Path) -> TestResult<SqliteStore> {
    let mut store = SqliteStore::open(path)?;
    let [a, b, _] = fixtures()?;
    let mut first = a.bibliography();
    first.doi = Some("https://doi.org/10.9999/DEMO".into());
    let mut second = first.clone();
    second.doi = Some("10.9999/demo".into());
    second.abstract_text = Some("New abstract".into());
    for (key, work) in [
        (a.id.as_str(), first),
        ("two", second),
        ("other", b.bibliography()),
    ] {
        store.insert(&CitationKey::new(key).ok_or("bad key")?, &work)?;
    }
    Ok(store)
}

#[test]
fn aliases_and_title_matches_are_not_offered_twice_and_dismissal_expires_on_edit() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("db");
    let mut store = seeded(&db)?;
    let mut scan = store.duplicate_scan()?;
    let pair = scan
        .next_pair(&mut store, &BTreeSet::new())?
        .ok_or("match")?;
    assert!(pair.evidence().doi && pair.evidence().title_year);
    assert!(!pair.evidence().conflict);
    assert!(scan.next_pair(&mut store, &BTreeSet::new())?.is_none());
    let excluded = BTreeSet::from([pair.signature()]);
    assert!(
        store
            .duplicate_scan()?
            .next_pair(&mut store, &excluded)?
            .is_none()
    );
    rusqlite::Connection::open(&db)?
        .execute("UPDATE works SET doi='10.9999/different' WHERE id=2", [])?;
    let changed = store
        .duplicate_scan()?
        .next_pair(&mut store, &excluded)?
        .ok_or("conflict")?;
    assert!(changed.evidence().conflict);
    assert!(store.merge_duplicate(&changed, ReferenceId(1)).is_err());
    assert!(store.merge_duplicate(&pair, ReferenceId(1)).is_err());
    assert_eq!(store.list()?.len(), 3);
    Ok(())
}

#[test]
fn consolidation_preserves_keys_files_and_labels_and_can_be_undone() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("db");
    let mut store = seeded(&db)?;
    let source = dir.path().join("article.pdf");
    fs::write(&source, b"%PDF-1.7\ntest\n%%EOF")?;
    let pdf = store.attach(
        ReferenceId(2),
        &source,
        AttachmentRole::Main,
        AttachmentMode::Managed,
    )?;
    let conn = rusqlite::Connection::open(&db)?;
    conn.execute_batch(
        "INSERT INTO labels VALUES(1,'tag','Tag');INSERT INTO work_labels VALUES(2,1);",
    )?;
    let initial = store.list()?;
    let pair = store
        .duplicate_scan()?
        .next_pair(&mut store, &BTreeSet::new())?
        .ok_or("match")?;
    let undo = store.merge_duplicate(&pair, ReferenceId(1))?;
    let active = store.list()?;
    assert_eq!(active.len(), 2);
    assert_eq!(active[0].citation_key, initial[0].citation_key);
    assert_eq!(
        active[0].bibliography.abstract_text.as_deref(),
        Some("New abstract")
    );
    assert_eq!(store.attachments(ReferenceId(1))?[0].id, pdf.id);
    assert_eq!(
        conn.query_row("SELECT count(*) FROM work_labels", [], |r| r
            .get::<_, i64>(0))?,
        2
    );
    assert!(store.merge_duplicate(&pair, ReferenceId(1)).is_err());
    store.undo_duplicate_merge(&undo)?;
    assert_eq!(store.list()?, initial);
    assert_eq!(store.attachments(ReferenceId(2))?, [pdf]);
    assert_eq!(
        conn.query_row("SELECT count(*) FROM work_labels", [], |r| r
            .get::<_, i64>(0))?,
        1
    );
    assert!(store.undo_duplicate_merge(&undo).is_err());
    Ok(())
}

#[test]
fn stale_merge_and_undo_are_rejected_and_trash_is_never_a_candidate() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("db");
    let mut store = seeded(&db)?;
    let mut scan = store.duplicate_scan()?;
    let pair = scan
        .next_pair(&mut store, &BTreeSet::new())?
        .ok_or("match")?;
    let changed = rusqlite::Connection::open(&db)?;
    changed.execute("UPDATE works SET title='Late change' WHERE id=1", [])?;
    assert!(store.merge_duplicate(&pair, ReferenceId(2)).is_err());
    let new = store
        .duplicate_scan()?
        .next_pair(&mut store, &BTreeSet::new())?
        .ok_or("match")?;
    let undo = store.merge_duplicate(&new, ReferenceId(2))?;
    changed.execute("UPDATE works SET title='Newer' WHERE id=2", [])?;
    assert!(store.undo_duplicate_merge(&undo).is_err());
    assert!(
        store
            .duplicate_scan()?
            .next_pair(&mut store, &BTreeSet::new())?
            .is_none()
    );
    store.move_to_trash(&[ReferenceId(2)])?;
    assert!(store.undo_duplicate_merge(&undo).is_err());
    Ok(())
}

#[test]
fn duplicate_pdf_origin_rolls_back_every_change() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("db");
    let mut store = seeded(&db)?;
    for id in 1..=2 {
        store.import_attachment(
            ReferenceId(id),
            dir.path(),
            "missing.pdf",
            AttachmentRole::Main,
        )?;
    }
    let records = store.list()?;
    let pair = store
        .duplicate_scan()?
        .next_pair(&mut store, &BTreeSet::new())?
        .ok_or("match")?;
    assert!(store.merge_duplicate(&pair, ReferenceId(1)).is_err());
    assert_eq!(store.list()?, records);
    assert_eq!(store.attachments(ReferenceId(2))?.len(), 1);
    Ok(())
}

#[test]
fn additional_conflicting_identifier_never_permits_merge() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("db");
    let mut store = seeded(&db)?;
    rusqlite::Connection::open(&db)?.execute(
        "INSERT INTO work_metadata VALUES(2,0,'doi','10.9999/other',NULL)",
        [],
    )?;
    let pair = store
        .duplicate_scan()?
        .next_pair(&mut store, &BTreeSet::new())?
        .ok_or("match")?;
    assert!(pair.evidence().conflict);
    assert!(store.merge_duplicate(&pair, ReferenceId(2)).is_err());
    Ok(())
}

#[test]
fn merged_import_replay_keeps_its_history_and_reverts_on_undo() -> TestResult {
    use reference_import::Format;
    use reference_storage::transfer::{self, Action, Status};
    use std::sync::atomic::AtomicBool;
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("db");
    let mut store = SqliteStore::open(&db)?;
    let file = dir.path().join("works.ris");
    fs::write(
        &file,
        "TY  - JOUR\nID  - A\nTI  - Alpha\nDO  - 10.1234/demo\nER  -\nTY  - JOUR\nID  - B\nTI  - Beta\nDO  - 10.1234/demo\nER  -\n",
    )?;
    let preview = || transfer::preview(&db, &file, Format::Ris, "test", None);
    transfer::apply(
        &db,
        &preview()?,
        &[Action::Insert, Action::Separate],
        &AtomicBool::new(false),
        |_| {},
    )?;
    let pair = store
        .duplicate_scan()?
        .next_pair(&mut store, &BTreeSet::new())?
        .ok_or("match")?;
    let undo = store.merge_duplicate(&pair, ReferenceId(1))?;
    let rows = preview()?.rows;
    assert_eq!(rows[0].status, Status::Existing);
    assert_eq!(rows[1].status, Status::Trashed);
    store.undo_duplicate_merge(&undo)?;
    assert!(preview()?.rows.iter().all(|r| r.status == Status::Existing));
    Ok(())
}
