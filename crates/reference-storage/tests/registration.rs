mod support;

use reference_application::{Library, RegistrationError, TrashEntry};
use reference_domain::{Author, Bibliography, ReferenceKind};
use reference_storage::SqliteStore;
use rusqlite::Connection;
use support::{TestResult, fixtures};

#[test]
fn same_author_and_year_preserve_two_distinct_references() -> TestResult {
    let [a, b, _] = fixtures()?;
    assert_eq!((a.id.as_str(), b.id.as_str()), ("study2024a", "study2024b"));
    assert_eq!(a.bibliography().authors, b.bibliography().authors);
    assert_eq!(a.bibliography().year, b.bibliography().year);
    let dir = tempfile::tempdir()?;
    let mut library = Library::new(SqliteStore::open(dir.path().join("library.sqlite"))?);
    let id_a = library.register(&a.id, &a.bibliography())?;
    let id_b = library.register(&b.id, &b.bibliography())?;
    let records = library.list()?;
    assert_eq!(records.len(), 2);
    assert_ne!(id_a, id_b);
    for (id, source) in [(id_a, a), (id_b, b)] {
        let saved = records
            .iter()
            .find(|record| record.id == id)
            .ok_or("missing record")?;
        assert_eq!(saved.citation_key.as_str(), source.id);
        assert_eq!(saved.bibliography, source.bibliography());
    }
    Ok(())
}

#[test]
fn duplicate_key_never_replaces_a_work_or_adds_authors() -> TestResult {
    let [a, b, _] = fixtures()?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut second = Library::new(SqliteStore::open(&path)?);
    library.register(&a.id, &a.bibliography())?;
    let before = library.list()?;
    assert!(matches!(
        second.register(&a.id, &b.bibliography()),
        Err(RegistrationError::DuplicateCitationKey)
    ));
    assert_eq!(library.list()?, before);
    let db = Connection::open(path)?;
    let count: i64 = db.query_row("SELECT count(*) FROM authors", [], |row| row.get(0))?;
    assert_eq!(count, 1);
    Ok(())
}

fn undated_work() -> Bibliography {
    Bibliography {
        kind: ReferenceKind::JournalArticle,
        title: "An Author's Guide".to_owned(),
        authors: vec![
            Author::Person {
                family: "Zhang".into(),
                given: "Yun".into(),
            },
            Author::Organization("Methods Group".into()),
            Author::Person {
                family: "Adams".into(),
                given: "Alex".into(),
            },
        ],
        year: None,
        container_title: None,
        doi: None,
        pmid: None,
        abstract_text: None,
        metadata: Vec::new(),
    }
}

#[test]
fn optional_details_preserve_spelling_and_line_breaks_until_purge() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let work = Bibliography {
        pmid: Some("00123456".into()),
        abstract_text: Some("  \u{6982}\u{8981}\r\n\tA's \"quote\"\n%_* \u{03b1}\0B  ".into()),
        ..undated_work()
    };
    let mut library = Library::new(SqliteStore::open(&path)?);
    let work_id = library.register("study", &work)?;
    let original = library.list()?.remove(0);
    library.move_to_trash(&[work_id])?;
    drop(library);
    let db = Connection::open(&path)?;
    let entry = || -> TestResult<TrashEntry> {
        let id = db.query_row(
            "SELECT id FROM trash WHERE work_id = ?1",
            [work_id.0],
            |row| row.get(0),
        )?;
        Ok(TrashEntry { work_id, id })
    };
    let mut library = Library::new(SqliteStore::open(&path)?);
    library.restore(&[entry()?])?;
    assert_eq!(library.list()?[0].bibliography, work);
    library.move_to_trash(&[work_id])?;
    library.delete_permanently(&[entry()?])?;
    assert!(!db.prepare("SELECT 1 FROM work_details")?.exists([])?);
    let token = db.query_row(
        "SELECT token FROM citation_ids WHERE work_id=?1",
        [work_id.0],
        |row| row.get(0),
    )?;
    assert_eq!(
        reference_domain::citation_id(token),
        original.citation_key.publication()
    );
    library.register("replacement", &work)?;
    assert_ne!(
        library.list()?[0].citation_key.public_id(),
        original.citation_key.public_id()
    );
    Ok(())
}

#[test]
fn failed_details_insert_rolls_back_work_and_authors() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let db = Connection::open(&path)?;
    db.execute_batch(
        "CREATE TRIGGER fail_details BEFORE INSERT ON work_details
         BEGIN SELECT RAISE(ABORT, 'details failed'); END;",
    )?;
    let work = Bibliography {
        pmid: Some("12345".into()),
        ..undated_work()
    };
    assert!(matches!(
        library.register("study", &work),
        Err(RegistrationError::Storage(_))
    ));
    assert!(library.list()?.is_empty());
    assert!(!db.prepare("SELECT 1 FROM authors")?.exists([])?);
    Ok(())
}

#[test]
fn failure_on_second_author_rolls_back_the_entire_registration() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let db = Connection::open(&path)?;
    db.execute_batch(
        "CREATE TRIGGER fail_author BEFORE INSERT ON authors WHEN NEW.position = 1
         BEGIN SELECT RAISE(ABORT, 'second author failed'); END;",
    )?;
    let work = undated_work();
    assert!(matches!(
        library.register("guide", &work),
        Err(RegistrationError::Storage(_))
    ));
    assert!(library.list()?.is_empty());
    let count: i64 = db.query_row("SELECT count(*) FROM authors", [], |row| row.get(0))?;
    assert_eq!(count, 0);
    db.execute_batch("DROP TRIGGER fail_author")?;
    library.register("guide", &work)?;
    Ok(())
}

#[test]
fn reopen_preserves_author_order_and_unknown_year_and_doi() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let work = undated_work();
    let id = {
        let mut library = Library::new(SqliteStore::open(&path)?);
        library.register("guide", &work)?
    };
    let library = Library::new(SqliteStore::open(path)?);
    let records = library.list()?;
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].id, id);
    assert_eq!(records[0].bibliography, work);
    Ok(())
}

#[test]
fn newer_database_is_rejected_without_modifying_the_file() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    {
        let mut library = Library::new(SqliteStore::open(&path)?);
        library.register("guide", &undated_work())?;
    }
    Connection::open(&path)?.pragma_update(None, "user_version", 999)?;
    let bytes = std::fs::read(&path)?;
    assert!(SqliteStore::open(&path).is_err());
    assert_eq!(std::fs::read(path)?, bytes);
    Ok(())
}

#[test]
fn library_requires_a_persistent_file() {
    for path in ["", ":memory:", "file:temporary?mode=memory"] {
        assert!(SqliteStore::open(path).is_err());
    }
}

#[test]
fn writer_rechecks_schema_version_before_saving() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    Connection::open(&path)?.pragma_update(None, "user_version", 999)?;
    assert!(library.register("guide", &undated_work()).is_err());
    assert!(library.list()?.is_empty());
    Ok(())
}

#[test]
fn unrelated_unversioned_database_is_untouched() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("other.sqlite");
    Connection::open(&path)?.execute_batch("CREATE TABLE unrelated (name TEXT)")?;
    let bytes = std::fs::read(&path)?;
    assert!(SqliteStore::open(&path).is_err());
    assert_eq!(std::fs::read(path)?, bytes);
    Ok(())
}

#[test]
fn same_version_number_does_not_make_another_database_a_library() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("other.sqlite");
    Connection::open(&path)?
        .execute_batch("PRAGMA user_version = 1; CREATE TABLE unrelated (id INTEGER)")?;
    assert!(SqliteStore::open(&path).is_err());
    Ok(())
}

#[test]
fn blank_or_broken_citation_keys_are_rejected_without_writing() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut library = Library::new(SqliteStore::open(dir.path().join("library.sqlite"))?);
    for key in ["", " ", "embedded space", "trailing\n", "nul\0byte"] {
        assert!(matches!(
            library.register(key, &undated_work()),
            Err(RegistrationError::InvalidCitationKey)
        ));
    }
    assert!(library.list()?.is_empty());
    Ok(())
}

#[test]
fn reopen_restores_all_three_fixtures_without_reseeding() -> TestResult {
    let sources = fixtures()?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let before = {
        let mut library = Library::new(SqliteStore::open(&path)?);
        for source in &sources {
            library.register(&source.id, &source.bibliography())?;
        }
        library.list()?
    };
    assert_eq!(before.len(), 3);
    for (record, source) in before.iter().zip(&sources) {
        assert_eq!(record.citation_key.as_str(), source.id);
        assert_eq!(record.bibliography, source.bibliography());
    }
    let group = &before[2];
    assert_eq!(group.citation_key.as_str(), "group2025");
    assert_eq!(group.bibliography.kind, ReferenceKind::Report);
    assert!(matches!(
        group.bibliography.authors.as_slice(),
        [Author::Organization(_)]
    ));
    let reopened = Library::new(SqliteStore::open(&path)?);
    assert_eq!(reopened.list()?, before);
    Ok(())
}

#[test]
fn books_chapters_and_other_works_keep_kind_and_optional_fields() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let kinds = [
        ReferenceKind::Book,
        ReferenceKind::Chapter,
        ReferenceKind::Other,
    ];
    let mut library = Library::new(SqliteStore::open(&path)?);
    for (index, kind) in kinds.iter().enumerate() {
        let work = Bibliography {
            kind: *kind,
            authors: Vec::new(),
            doi: Some(format!("10.1234/example.{index}")),
            ..undated_work()
        };
        library.register(&format!("work-{index}"), &work)?;
    }
    drop(library);
    let records = Library::new(SqliteStore::open(&path)?).list()?;
    assert_eq!(records.len(), kinds.len());
    for (index, record) in records.iter().enumerate() {
        assert_eq!(record.bibliography.kind, kinds[index]);
        assert_eq!(
            record.bibliography.doi,
            Some(format!("10.1234/example.{index}"))
        );
        assert!(record.bibliography.authors.is_empty());
    }
    Ok(())
}

#[test]
fn bundled_sqlite_supports_fts5_trigrams_for_original_titles() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let [a, b, _] = fixtures()?;
    let mut library = Library::new(SqliteStore::open(&path)?);
    library.register(&a.id, &a.bibliography())?;
    library.register(&b.id, &b.bibliography())?;
    let db = Connection::open(path)?;
    db.execute_batch(
        "CREATE VIRTUAL TABLE temp.probe USING fts5(title, tokenize='trigram');
         INSERT INTO probe SELECT title FROM works;",
    )?;
    let query: String = a.bibliography().title.chars().take(3).collect();
    let hits = db
        .prepare("SELECT title FROM probe WHERE probe MATCH ?1")?
        .query_map([query], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    assert_eq!(hits, [a.bibliography().title]);
    Ok(())
}

#[test]
fn word_bindings_follow_moves_but_never_create_or_reassign_missing_databases() -> TestResult {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("first.sqlite");
    let moved = dir.path().join("second.sqlite");
    assert!(SqliteStore::bind_word(&file).is_err());
    assert!(!file.exists());
    drop(SqliteStore::open(&file)?);
    assert!(SqliteStore::word_identity(&file).is_err());
    let id = SqliteStore::bind_word(&file)?;
    assert_eq!(id.len(), 32);
    assert!(id.bytes().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(id, SqliteStore::bind_word(&file)?);
    std::fs::rename(&file, &moved)?;
    drop(SqliteStore::open_existing(&moved)?);
    assert_eq!(id, SqliteStore::word_identity(&moved)?);
    drop(SqliteStore::open(&file)?);
    assert_ne!(id, SqliteStore::bind_word(&file)?);
    let db = Connection::open(&file)?;
    db.execute("DELETE FROM word_identity", [])?;
    assert!(SqliteStore::word_identity(&file).is_err());
    assert!(SqliteStore::bind_word(&file).is_err());
    Ok(())
}

#[test]
fn duplicate_labels_and_edits_do_not_change_or_reassign_public_ids() -> TestResult {
    use reference_application::naming::register_labeled;
    let [a, b, _] = fixtures()?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let label = "\u{5c71}\u{7530} 2026";
    register_labeled(&mut library, label, &a.bibliography(), "{year}")?;
    register_labeled(&mut library, label, &b.bibliography(), "{year}")?;
    let rows = library.list()?;
    assert!(rows.iter().all(|r| r.citation_key.label() == label));
    assert_ne!(
        rows[0].citation_key.public_id(),
        rows[1].citation_key.public_id()
    );
    let mut work = rows[0].bibliography.clone();
    work.year = Some(2027);
    library.edit_labeled(&rows[0], &work, "")?;
    assert!(library.edit_labeled(&rows[0], &work, "other").is_err());
    let reopened = Library::new(SqliteStore::open(&path)?).list()?;
    assert_eq!(reopened[0].citation_key.label(), "");
    assert_eq!(
        reopened[0].citation_key.public_id(),
        rows[0].citation_key.public_id()
    );
    assert_eq!(reopened[1], rows[1]);
    work.authors = vec![Author::Organization("\u{5c71}\u{7530}".into())];
    register_labeled(&mut library, "", &work, "{author}-{year}")?;
    assert_eq!(
        library.list()?[2].citation_key.label(),
        "\u{5c71}\u{7530}-2027"
    );
    Ok(())
}

#[test]
fn empty_titles_are_rejected_by_all_save_paths() -> TestResult {
    use reference_application::{EditError, naming};
    let [a, _, _] = fixtures()?;
    let dir = tempfile::tempdir()?;
    let mut library = Library::new(SqliteStore::open(dir.path().join("db"))?);
    library.register(&a.id, &a.bibliography())?;
    let original = library.list()?.remove(0);
    let mut blank = a.bibliography();
    blank.title = " \u{3000}\n ".into();
    assert!(library.register("other", &blank).is_err());
    assert!(naming::register_labeled(&mut library, "label", &blank, "{author}").is_err());
    assert!(naming::register(&mut library, "", &blank, "{year}").is_err());
    assert!(matches!(
        library.edit(&original, &blank),
        Err(EditError::InvalidTitle)
    ));
    assert_eq!(library.list()?, [original]);
    Ok(())
}
