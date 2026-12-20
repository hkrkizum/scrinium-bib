mod support;

use reference_application::{EditError, Library, RegistrationError, TrashEntry};
use reference_domain::{Author, MetadataField, ReferenceKind, field_name_ja};
use reference_storage::SqliteStore;
use rusqlite::Connection;
use support::{TestResult, fixtures};

fn field(name: &str, value: &str, author: Option<usize>) -> MetadataField {
    MetadataField {
        name: name.into(),
        value: value.into(),
        author,
    }
}

#[test]
fn all_standard_types_and_ordered_fields_round_trip() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut work = fixtures()?[0].bibliography();
    work.authors.push(Author::Organization("Consortium".into()));
    work.metadata = vec![
        field("affiliation", " Lab A\n\u{6771}\u{4eac}\0 ", Some(1)),
        field("mesh", "A", None),
        field("orcid", "0000-0001", Some(0)),
        field("mesh", "A", None),
        field("X-custom", "a\tb", None),
        field("affiliation", "Lab B", Some(1)),
    ];
    for &kind in ReferenceKind::ALL {
        work.kind = kind;
        library.register(kind.as_str(), &work)?;
    }
    drop(library);
    let reopened = Library::new(SqliteStore::open(path)?);
    let records = reopened.list()?;
    assert_eq!(records.len(), ReferenceKind::ALL.len());
    for (record, &kind) in records.iter().zip(ReferenceKind::ALL) {
        work.kind = kind;
        assert_eq!(record.bibliography, work);
        assert_eq!(record.citation_key.as_str(), kind.as_str());
    }
    Ok(())
}

#[test]
fn codes_are_stable_and_field_recommendations_are_localized() {
    for &kind in ReferenceKind::ALL {
        assert_eq!(ReferenceKind::from_code(kind.as_str()), Some(kind));
        assert!(!kind.name_en().is_empty());
        assert!(!kind.name_ja().is_ascii());
        for &key in kind.recommended_fields() {
            assert_ne!(field_name_ja(key), key, "{key}");
        }
    }
    assert_eq!(
        ReferenceKind::from_code("article-journal"),
        Some(ReferenceKind::JournalArticle)
    );
    assert_eq!(
        ReferenceKind::from_code("chapter"),
        Some(ReferenceKind::Chapter)
    );
    assert_eq!(ReferenceKind::from_code("unrecognized"), None);
    assert_eq!(field_name_ja("X-private"), "X-private");
    for (kind, key) in [
        (ReferenceKind::JournalArticle, "mesh"),
        (ReferenceKind::Chapter, "editor"),
        (ReferenceKind::Thesis, "university"),
        (ReferenceKind::Patent, "application-number"),
        (ReferenceKind::Dataset, "repository"),
        (ReferenceKind::ConferencePaper, "conference-name"),
    ] {
        assert!(kind.recommended_fields().contains(&key));
    }
}

#[test]
fn metadata_only_edits_detect_conflicts_and_can_be_cleared() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let source = &fixtures()?[0];
    let mut work = source.bibliography();
    library.register(&source.id, &work)?;
    let original = &library.list()?[0];
    let mut other = Library::new(SqliteStore::open(&path)?);
    work.metadata
        .push(field("affiliation", "Institute", Some(0)));
    other.edit(original, &work)?;
    assert!(matches!(
        library.edit(original, &original.bibliography),
        Err(EditError::Conflict)
    ));
    let updated = &library.list()?[0];
    assert_eq!(updated.bibliography, work);
    work.kind = ReferenceKind::Thesis;
    work.authors[0] = Author::Organization("Office".into());
    library.edit(updated, &work)?;
    assert_eq!(library.list()?[0].bibliography, work);
    work.metadata.clear();
    library.edit(&library.list()?[0], &work)?;
    assert_eq!(other.list()?[0].bibliography, work);
    Ok(())
}

#[test]
fn invalid_author_links_roll_back_registration_and_edit() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut library = Library::new(SqliteStore::open(dir.path().join("library.sqlite"))?);
    let mut work = fixtures()?[0].bibliography();
    work.metadata
        .push(field("affiliation", "Institute", Some(work.authors.len())));
    assert!(matches!(
        library.register("sample", &work),
        Err(RegistrationError::Storage(_))
    ));
    assert!(library.list()?.is_empty());
    work.metadata[0].author = Some(0);
    library.register("sample", &work)?;
    let before = library.list()?;
    work.authors.clear();
    work.title = "Revised".into();
    assert!(matches!(
        library.edit(&before[0], &work),
        Err(EditError::Storage(_))
    ));
    assert_eq!(library.list()?, before);
    Ok(())
}

#[test]
fn metadata_follows_trash_and_restore_until_purge() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut work = fixtures()?[0].bibliography();
    work.metadata
        .push(field("affiliation", "Institute", Some(0)));
    let work_id = library.register("sample", &work)?;
    let db = Connection::open(&path)?;
    let entry = || -> TestResult<TrashEntry> {
        let id = db.query_row(
            "SELECT id FROM trash WHERE work_id = ?1",
            [work_id.0],
            |row| row.get(0),
        )?;
        Ok(TrashEntry { id, work_id })
    };
    library.move_to_trash(&[work_id])?;
    library.restore(&[entry()?])?;
    assert_eq!(library.list()?[0].bibliography, work);
    library.move_to_trash(&[work_id])?;
    library.delete_permanently(&[entry()?])?;
    assert!(!db.prepare("SELECT 1 FROM work_metadata")?.exists([])?);
    Ok(())
}
