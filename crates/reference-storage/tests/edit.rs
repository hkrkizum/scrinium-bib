mod support;

use std::path::Path;

use reference_application::{EditError, Library};
use reference_domain::{Author, Bibliography, ReferenceKind};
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

fn corrected() -> Bibliography {
    Bibliography {
        kind: ReferenceKind::Chapter,
        title: "Updated title".into(),
        authors: vec![
            Author::Organization("Editorial Board".into()),
            Author::Person {
                family: "Jones".into(),
                given: "Jo".into(),
            },
        ],
        year: None,
        container_title: Some("Handbook".into()),
        doi: Some("10.1234/Example".into()),
        pmid: Some("2147483648".into()),
        metadata: Vec::new(),
        abstract_text: Some("Introduction\n\nFinal paragraph".into()),
    }
}

#[test]
fn edit_preserves_identity_author_order_and_other_works_after_reopen() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = seeded(&path)?;
    let mut expected = library.list()?;
    let work = corrected();
    library.edit(&expected[0], &work)?;
    expected[0].bibliography = work;
    assert_eq!(library.list()?, expected);
    drop(library);

    let mut reopened = Library::new(SqliteStore::open(path)?);
    assert_eq!(reopened.list()?, expected);
    let work = Bibliography {
        authors: Vec::new(),
        doi: None,
        pmid: None,
        abstract_text: None,
        container_title: None,
        year: Some(2026),
        ..corrected()
    };
    reopened.edit(&expected[0], &work)?;
    expected[0].bibliography = work;
    assert_eq!(reopened.list()?, expected);
    Ok(())
}

#[test]
fn invalid_title_and_missing_or_mismatched_original_leave_the_library_intact() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut library = seeded(&dir.path().join("library.sqlite"))?;
    let before = library.list()?;
    let blank = Bibliography {
        title: " \t".into(),
        ..corrected()
    };
    assert!(matches!(
        library.edit(&before[0], &blank),
        Err(EditError::InvalidTitle)
    ));
    let mut original = before[0].clone();
    original.id.0 = 0;
    assert!(matches!(
        library.edit(&original, &corrected()),
        Err(EditError::NotFound)
    ));
    original.id = before[1].id;
    original.bibliography = before[1].bibliography.clone();
    assert!(matches!(
        library.edit(&original, &corrected()),
        Err(EditError::Conflict)
    ));
    assert_eq!(library.list()?, before);
    Ok(())
}

#[test]
fn a_stale_edit_cannot_overwrite_a_concurrent_author_change() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut first = seeded(&path)?;
    let mut second = Library::new(SqliteStore::open(&path)?);
    let original = &first.list()?[0];
    let mut work = original.bibliography.clone();
    work.authors = corrected().authors;
    second.edit(original, &work)?;
    assert!(matches!(
        first.edit(original, &corrected()),
        Err(EditError::Conflict)
    ));
    assert_eq!(first.list()?[0].bibliography, work);
    Ok(())
}

#[test]
fn details_only_edits_detect_stale_copies_and_clear_fields_independently() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = seeded(&path)?;
    let mut other = Library::new(SqliteStore::open(&path)?);
    let mut previous = library.list()?[0].clone();
    for (pmid, text) in [
        (Some("0123"), None),
        (Some("0123"), Some("First line\nSecond line")),
        (Some("456"), Some("First line\nSecond line")),
        (None, Some("First line\nSecond line")),
        (None, Some("Updated")),
        (None, None),
    ] {
        let mut changed = previous.bibliography.clone();
        changed.pmid = pmid.map(str::to_owned);
        changed.abstract_text = text.map(str::to_owned);
        other.edit(&previous, &changed)?;
        assert!(matches!(
            library.edit(&previous, &corrected()),
            Err(EditError::Conflict)
        ));
        previous.bibliography = changed;
        assert_eq!(library.list()?[0], previous);
    }
    let db = Connection::open(path)?;
    assert!(!db.prepare("SELECT 1 FROM work_details")?.exists([])?);
    Ok(())
}

#[test]
fn failed_details_update_rolls_back_title_and_authors() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = seeded(&path)?;
    let mut changed = corrected();
    library.edit(&library.list()?[0], &changed)?;
    let before = library.list()?;
    Connection::open(&path)?.execute_batch(
        "CREATE TRIGGER fail_details BEFORE UPDATE ON work_details
         BEGIN SELECT RAISE(ABORT, 'details failed'); END;",
    )?;
    changed.title = "Replacement".into();
    changed.authors.clear();
    changed.pmid = None;
    assert!(matches!(
        library.edit(&before[0], &changed),
        Err(EditError::Storage(_))
    ));
    assert_eq!(library.list()?, before);
    Ok(())
}

#[test]
fn author_insert_failure_rolls_back_bibliography_and_author_replacement() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = seeded(&path)?;
    let before = library.list()?;
    Connection::open(path)?.execute_batch(
        "CREATE TRIGGER fail_author BEFORE INSERT ON authors WHEN NEW.position = 1
         BEGIN SELECT RAISE(ABORT, 'second author failed'); END;",
    )?;
    assert!(matches!(
        library.edit(&before[0], &corrected()),
        Err(EditError::Storage(_))
    ));
    assert_eq!(library.list()?, before);
    Ok(())
}

#[test]
fn edits_recheck_the_schema_inside_the_write_transaction() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = seeded(&path)?;
    let before = library.list()?;
    Connection::open(path)?.pragma_update(None, "user_version", 999)?;
    assert!(matches!(
        library.edit(&before[0], &corrected()),
        Err(EditError::Storage(StorageError::UnsupportedSchema(999)))
    ));
    assert_eq!(library.list()?, before);
    Ok(())
}
