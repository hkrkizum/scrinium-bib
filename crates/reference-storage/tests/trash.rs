mod support;

use std::path::Path;

use reference_application::{EditError, LabelError, Library, RegistrationError, TrashError};
use reference_domain::{LabelKind, ReferenceId};
use reference_storage::{SqliteStore, StorageError};
use rusqlite::Connection;
use support::{TestResult, fixtures};

fn seeded(path: &Path) -> TestResult<Library<SqliteStore>> {
    let mut library = Library::new(SqliteStore::open(path)?);
    for source in fixtures()? {
        library.register(&source.id, &source.bibliography())?;
    }
    Ok(library)
}

#[test]
fn restore_preserves_identity_authors_and_labels_across_restart() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = seeded(&path)?;
    let before = library.list()?;
    let a = &before[0];
    let b = &before[1];
    let tag = library.create_label(LabelKind::Tag, "Tag")?;
    let collection = library.create_label(LabelKind::Collection, "Collection")?;
    for label in [&tag, &collection] {
        library.set_membership(label.id, &[a.id], true)?;
    }
    library.move_to_trash(&[a.id, b.id])?;
    assert_eq!(library.list()?, before[2..]);
    assert!(matches!(
        library.edit(a, &b.bibliography),
        Err(EditError::NotFound)
    ));
    for assign in [false, true] {
        assert!(matches!(
            library.set_membership(tag.id, &[a.id], assign),
            Err(LabelError::NotFound)
        ));
    }
    assert!(matches!(
        library.register(a.citation_key.as_str(), &a.bibliography),
        Err(RegistrationError::DuplicateCitationKey)
    ));
    drop(library);
    let mut library = Library::new(SqliteStore::open(&path)?);
    let db = Connection::open(&path)?;
    library.restore(&[library.trash_entry(a.id)?, library.trash_entry(b.id)?])?;
    assert_eq!(library.list()?, before);
    let mut links =
        db.prepare("SELECT label_id FROM work_labels WHERE work_id = ?1 ORDER BY label_id")?;
    let kept = links
        .query_map([a.id.0], |row| row.get::<_, i64>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(kept, [tag.id.0, collection.id.0]);
    Ok(())
}

#[test]
fn stale_receipts_do_not_delete_or_restore_a_later_trash_entry() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = seeded(&path)?;
    let id = library.list()?[0].id;
    library.move_to_trash(&[id])?;
    let old = library.trash_entry(id)?;
    let mut other = Library::new(SqliteStore::open(&path)?);
    other.restore(&[other.trash_entry(id)?])?;
    assert!(!library.owns_trash(&[old]));
    assert!(matches!(
        library.delete_permanently(&[old]),
        Err(TrashError::Conflict)
    ));
    other.move_to_trash(&[id])?;
    let latest = library.trash_entry(id)?;
    assert_ne!(latest, old);
    assert!(!library.owns_trash(&[old]));
    assert!(library.owns_trash(&[latest]));
    assert!(matches!(library.restore(&[old]), Err(TrashError::Conflict)));
    assert!(matches!(
        library.delete_permanently(&[old]),
        Err(TrashError::Conflict)
    ));
    assert_eq!(library.trash_entry(id)?, latest);
    Ok(())
}

#[test]
fn trash_preflight_rejects_duplicates_and_recycled_receipts_without_a_write() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = seeded(&path)?;
    let works = library.list()?;
    let (a, b) = (works[0].id, works[1].id);
    library.move_to_trash(&[a, b])?;
    let first = library.trash_entry(a)?;
    let old = library.trash_entry(b)?;
    library.restore(&[old])?;
    library.move_to_trash(&[b])?;
    let current = library.trash_entry(b)?;
    // The backup gate must work without acquiring a writer lease.
    let before = std::fs::read(&path)?;
    let other = Connection::open(&path)?;
    other.execute_batch("BEGIN IMMEDIATE")?;
    assert!(library.owns_trash(&[current, first]));
    assert!(!library.owns_trash(&[]));
    assert!(!library.owns_trash(&[first, current, first]));
    assert!(!library.owns_trash(&[first, old]));
    other.execute_batch("ROLLBACK")?;
    assert_eq!(std::fs::read(&path)?, before);
    Ok(())
}

#[test]
fn permanent_delete_removes_only_selected_data_and_retires_the_key() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = seeded(&path)?;
    let db = Connection::open(&path)?;
    let before = library.list()?;
    let a = &before[0];
    let b = &before[1];
    let tag = library.create_label(LabelKind::Tag, "Tag")?;
    library.set_membership(tag.id, &[a.id, b.id], true)?;
    library.rebuild_search_index()?;
    library.move_to_trash(&[a.id, b.id])?;
    let entry = library.trash_entry(a.id)?;
    library.delete_permanently(&[entry])?;
    assert!(matches!(
        library.restore(&[entry]),
        Err(TrashError::Conflict)
    ));
    for table in ["trash", "authors", "work_labels"] {
        let mut query = db.prepare(&format!("SELECT 1 FROM {table} WHERE work_id = ?1"))?;
        assert!(!query.exists([a.id.0])?);
        assert!(query.exists([b.id.0])?);
    }
    library.restore(&[library.trash_entry(b.id)?])?;
    drop(library);
    let mut reopened = Library::new(SqliteStore::open(&path)?);
    assert_eq!(reopened.list()?, before[1..]);
    assert_eq!(reopened.labels()?, [tag]);
    assert!(matches!(
        reopened.register(a.citation_key.as_str(), &a.bibliography),
        Err(RegistrationError::DuplicateCitationKey)
    ));
    assert_ne!(reopened.register("another", &a.bibliography)?, a.id);
    Ok(())
}

#[test]
fn invalid_selections_roll_back_all_three_batch_operations() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = seeded(&path)?;
    let db = Connection::open(&path)?;
    let before = library.list()?;
    let a = before[0].id;
    let b = before[1].id;
    library.move_to_trash(&[b])?;
    for invalid in [b, ReferenceId(-1), a] {
        assert!(matches!(
            library.move_to_trash(&[a, invalid]),
            Err(TrashError::Conflict)
        ));
    }
    library.move_to_trash(&[a])?;
    let first = library.trash_entry(a)?;
    let second = library.trash_entry(b)?;
    // A stale receipt id still exists, but now points at a different work.
    db.execute(
        "UPDATE trash SET work_id = ?1 WHERE id = ?2",
        [before[2].id.0, second.id()],
    )?;
    let wrong_pair = second;
    assert!(!library.owns_trash(&[first, wrong_pair]));
    assert!(matches!(
        library.restore(&[wrong_pair]),
        Err(TrashError::Conflict)
    ));
    assert!(matches!(
        library.delete_permanently(&[wrong_pair]),
        Err(TrashError::Conflict)
    ));
    assert!(matches!(
        library.restore(&[first, wrong_pair]),
        Err(TrashError::Conflict)
    ));
    assert!(matches!(
        library.delete_permanently(&[first, wrong_pair]),
        Err(TrashError::Conflict)
    ));
    assert!(!db.prepare("SELECT 1 FROM retired_keys")?.exists([])?);
    db.execute(
        "UPDATE trash SET work_id = ?1 WHERE id = ?2",
        [b.0, second.id()],
    )?;
    library.restore(&[first, second])?;
    assert_eq!(library.list()?, before);
    Ok(())
}

#[test]
fn failed_purge_leaves_every_entry_restorable_and_no_key_retired() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = seeded(&path)?;
    let db = Connection::open(&path)?;
    let before = library.list()?;
    let a = before[0].id;
    let b = before[1].id;
    library.move_to_trash(&[a, b])?;
    let entries = [library.trash_entry(a)?, library.trash_entry(b)?];
    db.execute_batch(
        "CREATE TRIGGER fail_delete BEFORE DELETE ON works
        WHEN OLD.citation_key = 'study2024b' BEGIN SELECT RAISE(ABORT, 'delete failed'); END;",
    )?;
    assert!(matches!(
        library.delete_permanently(&entries),
        Err(TrashError::Storage(_))
    ));
    assert!(!db.prepare("SELECT 1 FROM retired_keys")?.exists([])?);
    library.restore(&entries)?;
    assert_eq!(library.list()?, before);
    Ok(())
}

#[test]
fn all_trash_writers_reject_newer_schemas() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = seeded(&path)?;
    let db = Connection::open(&path)?;
    let before = library.list()?;
    library.move_to_trash(&[before[0].id])?;
    let entry = library.trash_entry(before[0].id)?;
    db.pragma_update(None, "user_version", 999)?;
    for result in [
        library.move_to_trash(&[before[1].id]),
        library.restore(&[entry]),
        library.delete_permanently(&[entry]).map(|_| ()),
    ] {
        assert!(matches!(
            result,
            Err(TrashError::Storage(StorageError::UnsupportedSchema(999)))
        ));
    }
    assert_eq!(library.trash_entry(entry.work_id())?, entry);
    assert_eq!(library.list()?, before[1..]);
    Ok(())
}

#[test]
fn foreign_or_reopened_trash_receipts_cannot_restore_or_purge_even_in_a_mixed_batch() -> TestResult
{
    use reference_storage::{AttachmentMode, AttachmentRole};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let pdf = dir.path().join("main.pdf");
    std::fs::write(&pdf, b"%PDF-1.5\nbody\n%%EOF\n")?;
    let mut library = seeded(&path)?;
    let works = library.list()?;
    let ids = [works[0].id, works[1].id];
    let managed = SqliteStore::open_existing(&path)?.attach(
        ids[1],
        &pdf,
        AttachmentRole::Main,
        AttachmentMode::Managed,
    )?;
    library.move_to_trash(&ids)?;
    let first = library.list_rows(&ids, true)?[0]
        .trash
        .ok_or("missing trash entry")?;
    let copy = dir.path().join("copy.sqlite");
    std::fs::copy(&path, &copy)?;
    for other in [&copy, &path] {
        let mut second = Library::new(SqliteStore::open_existing(other)?);
        let foreign = second.list_rows(&ids, true)?[1]
            .trash
            .ok_or("missing trash entry")?;
        let before = std::fs::read(&path)?;
        for entries in [vec![foreign], vec![first, foreign]] {
            assert!(matches!(
                library.restore(&entries),
                Err(TrashError::Conflict)
            ));
            assert!(matches!(
                library.delete_permanently(&entries),
                Err(TrashError::Conflict)
            ));
        }
        assert_eq!(std::fs::read(&path)?, before);
    }
    let db = Connection::open(&path)?;
    for table in ["retired_keys", "attachment_cleanup"] {
        assert!(!db.prepare(&format!("SELECT 1 FROM {table}"))?.exists([])?);
    }
    assert_eq!(library.list_rows(&ids, true)?.len(), 2);
    assert!(managed.path.exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_deleted_and_replaced_file_invalidates_a_live_trash_session() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let old = dir.path().join("old.sqlite");
    let mut library = seeded(&path)?;
    let id = library.list()?[0].id;
    library.move_to_trash(&[id])?;
    let entry = library.list_rows(&[id], true)?[0]
        .trash
        .ok_or("missing trash entry")?;
    std::fs::rename(&path, &old)?;
    std::fs::copy(&old, &path)?;
    assert!(matches!(
        library.restore(&[entry]),
        Err(TrashError::Conflict)
    ));
    assert!(matches!(
        library.delete_permanently(&[entry]),
        Err(TrashError::Conflict)
    ));
    for db in [&old, &path] {
        assert!(
            Connection::open(db)?
                .prepare("SELECT 1 FROM trash")?
                .exists([])?
        );
    }
    Ok(())
}
