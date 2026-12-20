mod support;

use reference_application::{LabelError, Library};
use reference_domain::{LabelId, LabelKind, ReferenceId};
use reference_storage::{SqliteStore, StorageError};
use rusqlite::Connection;
use support::{TestResult, fixtures};

fn members(db: &Connection, id: LabelId) -> TestResult<Vec<ReferenceId>> {
    let mut query =
        db.prepare("SELECT work_id FROM work_labels WHERE label_id = ?1 ORDER BY work_id")?;
    Ok(query
        .query_map([id.0], |row| row.get(0).map(ReferenceId))?
        .collect::<Result<_, _>>()?)
}

#[test]
fn collections_and_tags_share_works_but_keep_independent_memberships() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let [a, b, _] = fixtures()?;
    let first = library.register(&a.id, &a.bibliography())?;
    let second = library.register(&b.id, &b.bibliography())?;
    let mut works = library.list()?;
    let left = library.create_label(LabelKind::Collection, "Study")?;
    let right = library.create_label(LabelKind::Collection, "Review")?;
    let tag = library.create_label(LabelKind::Tag, "Study")?;
    let other = library.create_label(LabelKind::Tag, "PHQ-9")?;
    for label in [&left, &right, &tag, &other] {
        library.set_membership(label.id, &[first, second, first], true)?;
    }
    library.set_membership(left.id, &[first], false)?;
    library.set_membership(other.id, &[first, second], false)?;
    library.set_membership(other.id, &[first, second], false)?;
    library.set_membership(tag.id, &[second], true)?;
    assert_eq!(library.list()?, works);

    let renamed = library.rename_label(&tag, "Revised")?;
    let collection = library.rename_label(&right, "Draft")?;
    assert_eq!((renamed.id, collection.id), (tag.id, right.id));
    let mut revised = works[0].bibliography.clone();
    revised.title = "Correction".into();
    library.edit(&works[0], &revised)?;
    works[0].bibliography = revised;
    drop(library);

    let reopened = Library::new(SqliteStore::open(&path)?);
    assert_eq!(reopened.list()?, works);
    let db = Connection::open(path)?;
    assert_eq!(members(&db, left.id)?, [second]);
    assert_eq!(members(&db, right.id)?, [first, second]);
    assert_eq!(members(&db, tag.id)?, [first, second]);
    assert!(members(&db, other.id)?.is_empty());
    assert_eq!(reopened.labels()?, [collection, left, other, renamed]);
    Ok(())
}

#[test]
fn names_are_trimmed_and_unique_only_within_their_kind() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut library = Library::new(SqliteStore::open(dir.path().join("library.sqlite"))?);
    let tag = library.create_label(LabelKind::Tag, "  PHQ-9 ")?;
    assert_eq!(tag.name, "PHQ-9");
    assert!(matches!(
        library.create_label(LabelKind::Tag, "PHQ-9"),
        Err(LabelError::DuplicateName)
    ));
    let second = library.create_label(LabelKind::Tag, "phq-9")?;
    assert!(matches!(
        library.rename_label(&second, " PHQ-9 "),
        Err(LabelError::DuplicateName)
    ));
    for invalid in ["", "   ", "A\nB", "tag\0", "\tTag"] {
        assert!(matches!(
            library.create_label(LabelKind::Tag, invalid),
            Err(LabelError::InvalidName)
        ));
        assert!(matches!(
            library.rename_label(&tag, invalid),
            Err(LabelError::InvalidName)
        ));
    }
    assert_eq!(library.rename_label(&tag, "PHQ-9")?, tag);
    assert_eq!(library.labels()?, [tag, second]);
    Ok(())
}

#[test]
fn stale_renames_cannot_overwrite_another_connection() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut first = Library::new(SqliteStore::open(&path)?);
    let mut second = Library::new(SqliteStore::open(path)?);
    let original = first.create_label(LabelKind::Collection, "Study")?;
    let updated = second.rename_label(&original, "  Draft  ")?;
    assert_eq!(updated.name, "Draft");
    assert!(matches!(
        first.rename_label(&original, "Old"),
        Err(LabelError::Conflict)
    ));
    let mut absent = original;
    absent.id = LabelId(-1);
    assert!(matches!(
        first.rename_label(&absent, "New"),
        Err(LabelError::NotFound)
    ));
    assert_eq!(first.labels()?, [updated]);
    Ok(())
}

#[test]
fn missing_members_abort_an_entire_assignment_or_removal() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let [a, _, _] = fixtures()?;
    let first = library.register(&a.id, &a.bibliography())?;
    let tag = library.create_label(LabelKind::Tag, "Study")?;
    let db = Connection::open(path)?;
    for assigned in [true, false] {
        library.set_membership(tag.id, &[first], !assigned)?;
        let before = members(&db, tag.id)?;
        assert!(matches!(
            library.set_membership(tag.id, &[first, ReferenceId(-1)], assigned),
            Err(LabelError::NotFound)
        ));
        assert!(matches!(
            library.set_membership(LabelId(-1), &[first], assigned),
            Err(LabelError::NotFound)
        ));
        assert_eq!(members(&db, tag.id)?, before);
    }
    Ok(())
}

#[test]
fn all_label_writers_reject_newer_schemas() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let [a, _, _] = fixtures()?;
    let id = library.register(&a.id, &a.bibliography())?;
    let tag = library.create_label(LabelKind::Tag, "Study")?;
    let db = Connection::open(path)?;
    db.pragma_update(None, "user_version", 999)?;
    for result in [
        library.create_label(LabelKind::Tag, "Other").map(|_| ()),
        library.rename_label(&tag, "Other").map(|_| ()),
        library.set_membership(tag.id, &[id], true),
    ] {
        assert!(matches!(
            result,
            Err(LabelError::Storage(StorageError::UnsupportedSchema(999)))
        ));
    }
    assert!(members(&db, tag.id)?.is_empty());
    assert_eq!(library.labels()?, [tag]);
    Ok(())
}
