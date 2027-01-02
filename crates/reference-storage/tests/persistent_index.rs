mod support;

use reference_application::{Library, SearchFilter, SearchRequest, SearchSort};
use reference_domain::{Author, LabelKind};
use reference_storage::SqliteStore;
use rusqlite::Connection;
use support::{TestResult, fixtures};

fn query(title: &str) -> SearchRequest<'_> {
    SearchRequest {
        filter: SearchFilter::TitleContains(title),
        sort: SearchSort::Registration,
        generation: 1,
        limit: 50,
        offset: 0,
    }
}

fn indexed_ids(db: &Connection) -> rusqlite::Result<Vec<i64>> {
    db.prepare("SELECT id FROM main.search_index ORDER BY id")?
        .query_map([], |row| row.get(0))?
        .collect()
}

#[test]
fn registrations_are_durable_and_reopening_does_not_reindex_unchanged_works() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let sample = fixtures()?;
    let first = library.register(&sample[0].id, &sample[0].bibliography())?;
    let second = library.register("b", &fixtures()?[1].bibliography())?;
    let db = Connection::open(&path)?;
    assert_eq!(indexed_ids(&db)?, [first.0, second.0]);
    db.execute_batch(
        "CREATE TABLE touched(id INTEGER);
         CREATE TRIGGER audit_index AFTER INSERT ON search_index BEGIN
             INSERT INTO touched VALUES(new.id);
         END;",
    )?;
    drop(library);
    let mut library = Library::new(SqliteStore::open(&path)?);
    assert_eq!(library.search(query("PHQ-9"))?.total, 1);
    let mut writer = Library::new(SqliteStore::open(&path)?);
    let tag = writer.create_label(LabelKind::Tag, "unrelated")?;
    writer.set_membership(tag.id, &[second], true)?;
    writer.move_to_trash(&[first])?;
    assert_eq!(library.search(query("PHQ-9"))?.total, 1);
    let saved = writer.list()?.remove(0);
    let mut edited = saved.bibliography.clone();
    edited.title = "Replacement".into();
    writer.edit(&saved, &edited)?;
    assert_eq!(library.search(query("PHQ-9"))?.total, 0);
    assert_eq!(library.search(query("replacement"))?.total, 1);
    let touched = db
        .prepare("SELECT id FROM touched")?
        .query_map([], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    assert_eq!(touched, [second.0]);
    Ok(())
}

#[test]
fn changes_from_plain_sqlite_are_reconciled_in_one_snapshot() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut work = fixtures()?[0].bibliography();
    work.authors = vec![Author::Organization("Group".into())];
    work.abstract_text = Some("Previous".into());
    library.register("a", &work)?;
    let db = Connection::open(&path)?;
    db.execute_batch(
        "BEGIN;
         UPDATE works SET title='Replacement';
         UPDATE authors SET organization='New team';
         UPDATE work_details SET abstract_text = 'Summary';
         COMMIT;",
    )?;
    assert_eq!(
        db.query_row("SELECT count(*) FROM search_dirty", [], |r| r
            .get::<_, i64>(0))?,
        1
    );
    for filter in [
        SearchFilter::AuthorContains("New team"),
        SearchFilter::AbstractContains("summary"),
        SearchFilter::TitleContains("replacement"),
    ] {
        assert_eq!(
            library
                .search(SearchRequest {
                    filter,
                    ..query("")
                })?
                .total,
            1
        );
    }
    assert!(!db.prepare("SELECT 1 FROM search_dirty")?.exists([])?);
    Ok(())
}

#[test]
fn index_write_failure_rolls_back_source_and_queue() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    library.register("a", &fixtures()?[0].bibliography())?;
    let saved = library.list()?.remove(0);
    let db = Connection::open(&path)?;
    db.execute_batch(
        "CREATE TRIGGER reject_changes BEFORE INSERT ON search_index BEGIN
           SELECT RAISE(ABORT, 'interrupted');
         END;",
    )?;
    let replacement = fixtures()?[1].bibliography();
    assert!(library.edit(&saved, &replacement).is_err());
    assert!(library.register("b", &replacement).is_err());
    assert_eq!(library.list()?, std::slice::from_ref(&saved));
    assert_eq!(indexed_ids(&db)?, [saved.id.0]);
    assert!(!db.prepare("SELECT 1 FROM search_dirty")?.exists([])?);
    assert_eq!(library.search(query("PHQ-9"))?.total, 0);
    Ok(())
}

#[test]
fn missing_derived_schema_is_restored_and_source_schema_is_not_recreated() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let sample = fixtures()?;
    library.register(&sample[1].id, &sample[1].bibliography())?;
    let before = library.search(query("PHQ-9"))?;
    drop(library);
    let db = Connection::open(&path)?;
    for damage in [
        "DROP TABLE search_fts",
        "DROP TABLE search_index",
        "DROP TRIGGER search_author_update",
        "DROP TABLE search_dirty",
        "DROP TABLE search_state",
        "DELETE FROM search_fts_docsize",
        "DELETE FROM search_index",
        "UPDATE search_index SET title = 'stale'",
        "UPDATE search_state SET revision = -1",
    ] {
        db.execute_batch(damage)?;
        let mut library = Library::new(SqliteStore::open(&path)?);
        assert_eq!(library.search(query("PHQ-9"))?, before, "{damage}");
        assert_eq!(
            db.query_row("SELECT count(*) FROM search_fts_docsize", [], |r| r
                .get::<_, i64>(0))?,
            1
        );
    }
    db.execute_batch("DROP TABLE search_index; DROP TABLE authors")?;
    let original = std::fs::read(&path)?;
    assert!(SqliteStore::open(&path).is_err());
    assert!(std::fs::read(&path)? == original);
    Ok(())
}

#[test]
fn live_ddl_invalidation_cannot_return_stale_results() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    library.register("a", &fixtures()?[1].bibliography())?;
    let db = Connection::open(&path)?;
    db.execute_batch("DROP TRIGGER search_work_update; UPDATE works SET title = 'Revised';")?;
    assert_eq!(library.search(query("PHQ-9"))?.total, 0);
    assert_eq!(library.search(query("revised"))?.total, 1);
    Ok(())
}

#[test]
fn search_repair_refuses_to_modify_an_orphaned_source() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    library.register("a", &fixtures()?[1].bibliography())?;
    drop(library);
    let db = Connection::open(&path)?;
    db.execute_batch(
        "PRAGMA foreign_keys = OFF; UPDATE authors SET work_id = 400;
         UPDATE search_state SET revision = -1;",
    )?;
    let original = std::fs::read(&path)?;
    assert!(SqliteStore::open(&path).is_err());
    assert!(std::fs::read(&path)? == original);
    Ok(())
}

#[test]
fn full_verification_compares_originals_and_fts_postings_independently() -> TestResult {
    use reference_application::{IndexMaintenance, ReferenceSearch};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    library.register("a", &fixtures()?[1].bibliography())?;
    let mut store = SqliteStore::open(&path)?;
    let db = Connection::open(&path)?;
    assert!(!store.verify_search_index()?);
    db.execute_batch("UPDATE works SET title='Pending'")?;
    assert!(!store.verify_search_index()?);
    assert_eq!(store.search(query("pending"))?.total, 1);
    db.execute_batch("UPDATE works SET title='Original'; DELETE FROM search_dirty;")?;
    assert!(store.verify_search_index()?);
    assert_eq!(store.search(query("original"))?.total, 1);
    db.execute_batch("INSERT INTO search_fts(search_fts) VALUES ('delete-all')")?;
    assert!(store.verify_search_index()?);
    assert!(!store.verify_search_index()?);
    assert_eq!(store.search(query("original"))?.total, 1);
    db.pragma_update(None, "user_version", 999)?;
    assert!(store.verify_search_index().is_err());
    assert!(store.rebuild_search_index().is_err());
    Ok(())
}

#[test]
fn revision_one_rebuilds_identifier_keys_without_rewriting_originals() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut work = fixtures()?[0].bibliography();
    work.doi = Some("https://DOI.org.:443/10.1000/A%3FB?source=j#p7".into());
    work.pmid = Some("PMID: \u{ff10}\u{ff11}23".into());
    library.register("test", &work)?;
    drop(library);
    let db = Connection::open(&path)?;
    db.execute_batch("UPDATE search_index SET doi='legacy',pmid='pmid: 0123'; DELETE FROM search_dirty; UPDATE search_state SET revision=1;")?;
    for _ in 0..2 {
        let mut library = Library::new(SqliteStore::open(&path)?);
        assert_eq!(library.list()?[0].bibliography, work);
        for filter in [
            SearchFilter::Pmid("0123"),
            SearchFilter::Pmid("PMID: 0123"),
            SearchFilter::Doi("10.1000/a%3fb"),
            SearchFilter::Advanced("pmid:\"PMID: 0123\""),
        ] {
            assert_eq!(
                library
                    .search(SearchRequest {
                        filter,
                        ..query("")
                    })?
                    .total,
                1
            );
        }
        assert_eq!(
            library
                .search(SearchRequest {
                    filter: SearchFilter::Pmid("123"),
                    ..query("")
                })?
                .total,
            0
        );
        assert_eq!(
            db.query_row("SELECT revision FROM search_state", [], |r| r
                .get::<_, i64>(0))?,
            3
        );
    }
    Ok(())
}

#[test]
fn revision_two_rebuilds_combining_keys_without_changing_source() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut work = fixtures()?[0].bibliography();
    work.title = "J\u{030c}ournal".into();
    Library::new(SqliteStore::open(&path)?).register("J", &work)?;
    let db = Connection::open(&path)?;
    db.execute_batch("UPDATE search_index SET title='j\u{030c}ournal'; DELETE FROM search_dirty; UPDATE search_state SET revision=2;")?;
    let mut library = Library::new(SqliteStore::open(&path)?);
    assert_eq!(library.search(query("\u{01f0}ournal"))?.total, 1);
    assert_eq!(library.list()?[0].bibliography, work);
    Ok(())
}
