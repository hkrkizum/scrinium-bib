use std::path::Path;

use reference_application::Library;
use reference_domain::{Author, ReferenceId};
use reference_storage::SqliteStore;
use rusqlite::Connection;

const APP_ID: i32 = i32::from_be_bytes(*b"SBIB");
const CURRENT_VERSION: i32 = 17;
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn version(db: &Connection) -> rusqlite::Result<i32> {
    db.pragma_query_value(None, "user_version", |row| row.get(0))
}

fn old_library(path: &Path) -> TestResult<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch(include_str!("../src/schema.sql"))?;
    db.pragma_update(None, "application_id", APP_ID)?;
    db.pragma_update(None, "user_version", 1)?;
    db.execute_batch(
        "INSERT INTO works(id, citation_key, kind, title) VALUES(17, 'guide', 'book', 'Guide');
         INSERT INTO authors(work_id, position, organization) VALUES(17, 0, 'Editors');",
    )?;
    Ok(db)
}

fn labeled_library(path: &Path) -> TestResult<Connection> {
    let db = old_library(path)?;
    db.execute_batch(include_str!("../src/labels.sql"))?;
    db.pragma_update(None, "user_version", 2)?;
    db.execute_batch(
        "INSERT INTO labels(id, kind, name) VALUES(4, 'tag', 'pilot'), (9, 'collection', 'source');
         INSERT INTO work_labels(work_id, label_id) VALUES(17, 4), (17, 9);",
    )?;
    Ok(db)
}

fn trash_library(path: &Path) -> TestResult<Connection> {
    let db = labeled_library(path)?;
    db.execute_batch(include_str!("../src/trash.sql"))?;
    db.pragma_update(None, "user_version", 3)?;
    db.execute_batch(
        "INSERT INTO trash(id, work_id) VALUES(42, 17);
         INSERT INTO retired_keys(citation_key) VALUES('removed');",
    )?;
    Ok(db)
}

fn check_trash(db: &Connection) -> TestResult {
    check_memberships(db)?;
    assert!(
        db.prepare("SELECT 1 FROM trash WHERE id = 42 AND work_id = 17")?
            .exists([])?
    );
    assert!(
        db.prepare("SELECT 1 FROM retired_keys WHERE citation_key = 'removed'")?
            .exists([])?
    );
    Ok(())
}

fn check_memberships(db: &Connection) -> TestResult {
    let mut query = db.prepare(
        "SELECT label_id, kind, name FROM work_labels JOIN labels ON labels.id = label_id
         WHERE work_id = 17 ORDER BY label_id",
    )?;
    let rows = query
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    assert_eq!(
        rows,
        [
            (4, "tag".into(), "pilot".into()),
            (9, "collection".into(), "source".into())
        ]
    );
    Ok(())
}

#[test]
fn a_new_library_starts_at_the_current_version_without_a_backup() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("new.sqlite");
    drop(SqliteStore::open(&path)?);
    let db = Connection::open(&path)?;
    assert_eq!(version(&db)?, CURRENT_VERSION);
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
    db.execute_batch(
        "PRAGMA foreign_keys = ON;
         INSERT INTO works(id, citation_key, kind, title) VALUES(17, 'guide', 'book', 'Guide');
         INSERT INTO trash(work_id) VALUES(17);
         INSERT INTO retired_keys(citation_key) VALUES('old-key');",
    )?;
    assert!(
        db.execute("INSERT INTO trash(work_id) VALUES(17)", [])
            .is_err()
    );
    assert!(
        db.execute("INSERT INTO trash(work_id) VALUES(99)", [])
            .is_err()
    );
    assert!(
        db.execute(
            "INSERT INTO retired_keys(citation_key) VALUES('old-key')",
            []
        )
        .is_err()
    );
    db.execute_batch(
        "INSERT INTO labels(kind, name) VALUES('tag', 'pilot'), ('collection', 'pilot');",
    )?;
    assert!(
        db.execute("INSERT INTO labels(kind, name) VALUES ('tag', 'pilot')", [])
            .is_err()
    );
    assert!(
        db.execute(
            "INSERT INTO labels(kind, name) VALUES ('other', 'pilot')",
            []
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn migration_and_recovery_include_committed_wal_data_and_keep_the_backup() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("works.sqlite");
    let backup = dir.path().join("works.sqlite.v1.sqlite3");
    let writer = old_library(&path)?;
    writer.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA wal_autocheckpoint = 0;
         UPDATE works SET title = 'WAL revision';",
    )?;
    let records = Library::new(SqliteStore::open(&path)?).list()?;
    assert_eq!(version(&writer)?, CURRENT_VERSION);
    assert!(!dir.path().join("works.sqlite.v2.sqlite3").exists());
    assert!(!dir.path().join("works.sqlite.v3.sqlite3").exists());
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].id, ReferenceId(17));
    assert_eq!(records[0].citation_key.as_str(), "guide");
    assert_eq!(records[0].bibliography.title, "WAL revision");
    assert_eq!(
        records[0].bibliography.authors,
        [Author::Organization("Editors".into())]
    );
    drop(writer);
    let original_backup = std::fs::read(&backup)?;
    let restored = dir.path().join("restored.sqlite");
    std::fs::copy(&backup, &restored)?;
    assert_eq!(version(&Connection::open(&restored)?)?, 1);
    // The pre-ID snapshot predates both independent upgrades.
    let copy = Library::new(SqliteStore::open(&restored)?).list()?;
    assert_eq!(copy.len(), 1);
    assert_eq!(copy[0].id, records[0].id);
    assert_eq!(copy[0].bibliography, records[0].bibliography);
    assert_eq!(
        copy[0].citation_key.as_str(),
        records[0].citation_key.as_str()
    );
    assert_ne!(
        copy[0].citation_key.public_id(),
        records[0].citation_key.public_id()
    );
    assert_eq!(Library::new(SqliteStore::open(&path)?).list()?, records);
    assert_eq!(std::fs::read(backup)?, original_backup);
    assert!(!dir.path().join("works.sqlite.v1.1.sqlite3").exists());
    Ok(())
}

#[test]
fn v2_upgrade_keeps_label_links_and_a_reusable_v2_backup() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("labeled.sqlite");
    let db = labeled_library(&path)?;
    drop(SqliteStore::open(&path)?);
    assert_eq!(version(&db)?, CURRENT_VERSION);
    assert!(!dir.path().join("labeled.sqlite.v3.sqlite3").exists());
    check_memberships(&db)?;
    assert!(
        !db.prepare("SELECT 1 FROM trash UNION ALL SELECT 1 FROM retired_keys")?
            .exists([])?
    );
    let copy = dir.path().join("labeled.sqlite.v2.sqlite3");
    let restored = dir.path().join("restored.sqlite");
    std::fs::copy(&copy, &restored)?;
    let old = Connection::open(&restored)?;
    assert_eq!(version(&old)?, 2);
    check_memberships(&old)?;
    drop(SqliteStore::open(restored)?);
    assert_eq!(version(&old)?, CURRENT_VERSION);
    check_memberships(&old)?;
    drop(SqliteStore::open(path)?);
    assert!(!dir.path().join("labeled.sqlite.v2.1.sqlite3").exists());
    Ok(())
}

#[test]
fn v2_failure_rolls_back_trash_and_preserves_labels_and_earlier_backups() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("retry.sqlite");
    let db = labeled_library(&path)?;
    db.execute_batch("CREATE INDEX retired_keys ON works(title)")?;
    assert!(SqliteStore::open(&path).is_err());
    assert_eq!(version(&db)?, 2);
    check_memberships(&db)?;
    assert!(
        !db.prepare("SELECT 1 FROM sqlite_schema WHERE name = 'trash'")?
            .exists([])?
    );
    let first = dir.path().join("retry.sqlite.v2.sqlite3");
    let original = std::fs::read(&first)?;
    db.execute_batch("DROP INDEX retired_keys")?;
    drop(SqliteStore::open(path)?);
    assert_eq!(version(&db)?, CURRENT_VERSION);
    check_memberships(&db)?;
    assert_eq!(std::fs::read(first)?, original);
    let retry = Connection::open(dir.path().join("retry.sqlite.v2.1.sqlite3"))?;
    assert_eq!(version(&retry)?, 2);
    check_memberships(&retry)?;
    Ok(())
}

#[test]
fn v3_upgrade_keeps_trash_retired_keys_and_memberships_in_the_backup_and_library() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("trashed.sqlite");
    let db = trash_library(&path)?;
    drop(SqliteStore::open(&path)?);
    assert_eq!(version(&db)?, CURRENT_VERSION);
    check_trash(&db)?;
    assert!(!db.prepare("SELECT 1 FROM work_details")?.exists([])?);
    let original = dir.path().join("trashed.sqlite.v3.sqlite3");
    let restored = dir.path().join("restored.sqlite");
    std::fs::copy(&original, &restored)?;
    let copy = Connection::open(&restored)?;
    assert_eq!(version(&copy)?, 3);
    check_trash(&copy)?;
    drop(SqliteStore::open(restored)?);
    assert_eq!(version(&copy)?, CURRENT_VERSION);
    check_trash(&copy)?;
    drop(SqliteStore::open(path)?);
    assert!(!dir.path().join("trashed.sqlite.v3.1.sqlite3").exists());
    Ok(())
}

#[test]
fn a_failed_v3_upgrade_leaves_trash_and_classification_intact_for_retry() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("retry.sqlite");
    let db = trash_library(&path)?;
    db.execute_batch("CREATE INDEX work_details ON works(title)")?;
    assert!(SqliteStore::open(&path).is_err());
    assert_eq!(version(&db)?, 3);
    check_trash(&db)?;
    let backup = dir.path().join("retry.sqlite.v3.sqlite3");
    let original = std::fs::read(&backup)?;
    db.execute_batch("DROP INDEX work_details")?;
    drop(SqliteStore::open(path)?);
    assert_eq!(version(&db)?, CURRENT_VERSION);
    check_trash(&db)?;
    assert_eq!(std::fs::read(backup)?, original);
    let retry = Connection::open(dir.path().join("retry.sqlite.v3.1.sqlite3"))?;
    assert_eq!(version(&retry)?, 3);
    check_trash(&retry)?;
    Ok(())
}

#[test]
fn v4_upgrade_preserves_details_authors_and_trash_and_keeps_a_recovery_copy() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("details.sqlite");
    let db = trash_library(&path)?;
    db.execute_batch(include_str!("../src/work_details.sql"))?;
    db.execute_batch(
        "PRAGMA user_version = 4;
         INSERT INTO work_details VALUES(17, '00017', 'Summary');
         INSERT INTO authors(work_id, position, organization) VALUES(17, 1, 'Reviewers');",
    )?;
    let mut library = Library::new(SqliteStore::open(&path)?);
    assert_eq!(version(&db)?, CURRENT_VERSION);
    check_trash(&db)?;
    assert!(!db.prepare("SELECT 1 FROM work_metadata")?.exists([])?);
    let copy = Connection::open(dir.path().join("details.sqlite.v4.sqlite3"))?;
    assert_eq!(version(&copy)?, 4);
    check_trash(&copy)?;
    let receipt = library.trash_entry(ReferenceId(17))?;
    assert_eq!(receipt.id(), 42);
    library.restore(&[receipt])?;
    let work = &library.list()?[0];
    assert_eq!(work.id, ReferenceId(17));
    assert_eq!(work.citation_key.as_str(), "guide");
    assert_eq!(work.bibliography.pmid.as_deref(), Some("00017"));
    assert_eq!(work.bibliography.abstract_text.as_deref(), Some("Summary"));
    assert!(work.bibliography.metadata.is_empty());
    assert_eq!(
        work.bibliography.authors,
        [
            Author::Organization("Editors".into()),
            Author::Organization("Reviewers".into())
        ]
    );
    Ok(())
}

#[test]
fn v4_details_are_optional_unique_and_deleted_with_the_work() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("details.sqlite");
    drop(SqliteStore::open(&path)?);
    let db = Connection::open(path)?;
    db.execute_batch(
        "PRAGMA foreign_keys = ON;
         INSERT INTO works(id, citation_key, kind, title) VALUES(17, 'guide', 'book', 'Guide');
         INSERT INTO work_details(work_id) VALUES(17);",
    )?;
    assert!(
        db.execute("INSERT INTO work_details(work_id) VALUES(17)", [])
            .is_err()
    );
    assert!(
        db.execute("INSERT INTO work_details(work_id) VALUES(99)", [])
            .is_err()
    );
    db.execute("DELETE FROM works WHERE id = 17", [])?;
    assert!(!db.prepare("SELECT 1 FROM work_details")?.exists([])?);
    Ok(())
}

#[test]
fn v4_header_without_the_cascade_is_rejected_before_writing() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("malformed.sqlite");
    let db = trash_library(&path)?;
    db.execute_batch(
        "CREATE TABLE work_details (
             work_id INTEGER PRIMARY KEY REFERENCES works(id),
             pmid TEXT, abstract_text TEXT
         ) STRICT;
         PRAGMA user_version = 4;",
    )?;
    drop(db);
    let original = std::fs::read(&path)?;
    assert!(SqliteStore::open(&path).is_err());
    assert_eq!(std::fs::read(path)?, original);
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn v3_header_with_incompatible_trash_tables_is_rejected_without_writing() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("malformed.sqlite");
    let db = labeled_library(&path)?;
    db.execute_batch(
        "CREATE TABLE trash(work_id INTEGER);
         CREATE TABLE retired_keys(citation_key TEXT PRIMARY KEY) STRICT;
         PRAGMA user_version = 3;",
    )?;
    drop(db);
    let original = std::fs::read(&path)?;
    assert!(SqliteStore::open(&path).is_err());
    assert_eq!(std::fs::read(path)?, original);
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn unsupported_and_incomplete_libraries_are_never_backed_up_or_modified() -> TestResult {
    let dir = tempfile::tempdir()?;
    for (app, schema) in [(APP_ID, 999), (0, 1), (APP_ID, 1), (APP_ID, 2)] {
        let path = dir.path().join(format!("{app}-{schema}.sqlite"));
        let db = Connection::open(&path)?;
        db.pragma_update(None, "application_id", app)?;
        db.pragma_update(None, "user_version", schema)?;
        db.execute_batch("CREATE TABLE works(id INTEGER PRIMARY KEY)")?;
        drop(db);
        let original = std::fs::read(&path)?;
        assert!(SqliteStore::open(&path).is_err());
        assert_eq!(std::fs::read(path)?, original);
    }
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 4);
    Ok(())
}

#[test]
fn failed_schema_change_rolls_back_and_retry_keeps_the_first_backup() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("retry.db");
    let db = old_library(&path)?;
    // A failure in the v4 statement must roll back the v2 and v3 tables too.
    db.execute_batch("CREATE INDEX work_details ON works(title)")?;
    assert!(SqliteStore::open(&path).is_err());
    assert_eq!(version(&db)?, 1);
    assert!(
        !db.prepare(
            "SELECT 1 FROM sqlite_schema WHERE name IN ('labels', 'work_labels', 'trash', 'retired_keys')"
        )?
        .exists([])?
    );
    let first = dir.path().join("retry.db.v1.sqlite3");
    let original = std::fs::read(&first)?;
    db.execute_batch("DROP INDEX work_details")?;
    assert_eq!(Library::new(SqliteStore::open(&path)?).list()?.len(), 1);
    assert_eq!(version(&db)?, CURRENT_VERSION);
    assert_eq!(std::fs::read(first)?, original);
    assert_eq!(
        version(&Connection::open(dir.path().join("retry.db.v1.1.sqlite3"))?)?,
        1
    );
    Ok(())
}

#[test]
fn an_orphaned_author_prevents_upgrade_before_a_backup_is_made() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("orphan.sqlite");
    let db = old_library(&path)?;
    db.execute_batch("PRAGMA foreign_keys = OFF; DELETE FROM works WHERE id = 17")?;
    assert!(SqliteStore::open(&path).is_err());
    assert_eq!(version(&db)?, 1);
    assert!(!dir.path().join("orphan.sqlite.v1.sqlite3").exists());
    Ok(())
}

#[test]
fn orphaned_journals_are_not_attached_to_recovery_copies() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("old.db");
    drop(old_library(&path)?);
    let sidecar = dir.path().join("old.db.v1.sqlite3-wal");
    std::fs::write(&sidecar, b"other database")?;
    drop(SqliteStore::open(path)?);
    assert!(!dir.path().join("old.db.v1.sqlite3").exists());
    assert_eq!(std::fs::read(sidecar)?, b"other database");
    assert_eq!(
        version(&Connection::open(dir.path().join("old.db.v1.1.sqlite3"))?)?,
        1
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn dangling_sidecar_symlinks_reserve_the_backup_name() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("old.db");
    drop(old_library(&path)?);
    let occupied = [
        ("old.db.v1.sqlite3", "-journal"),
        ("old.db.v1.1.sqlite3", "-wal"),
        ("old.db.v1.2.sqlite3", "-shm"),
    ];
    let missing = dir.path().join("missing");
    for (name, suffix) in occupied {
        std::os::unix::fs::symlink(&missing, dir.path().join(format!("{name}{suffix}")))?;
    }
    drop(SqliteStore::open(path)?);
    for (name, suffix) in occupied {
        assert!(!dir.path().join(name).exists());
        assert_eq!(
            std::fs::read_link(dir.path().join(format!("{name}{suffix}")))?,
            missing
        );
    }
    assert_eq!(
        version(&Connection::open(dir.path().join("old.db.v1.3.sqlite3"))?)?,
        1
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn a_backup_publication_error_leaves_the_original_unchanged() -> TestResult {
    let dir = tempfile::tempdir()?;
    // On Linux the journal fits NAME_MAX (255 bytes), the backup name does not.
    let path = dir.path().join("x".repeat(246));
    drop(old_library(&path)?);
    let before = std::fs::read(&path)?;
    assert!(matches!(
        SqliteStore::open(&path),
        Err(reference_storage::StorageError::Backup(_))
    ));
    assert_eq!(std::fs::read(&path)?, before);
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn simultaneous_openers_migrate_only_once() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("race.sqlite");
    drop(old_library(&path)?);
    let gate = std::sync::Barrier::new(2);
    std::thread::scope(|scope| -> TestResult {
        let open = || {
            gate.wait();
            SqliteStore::open(&path).map(drop)
        };
        let other = scope.spawn(open);
        open()?;
        other.join().map_err(|_| "second opener failed")??;
        Ok(())
    })?;
    assert_eq!(version(&Connection::open(path)?)?, CURRENT_VERSION);
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 2);
    Ok(())
}

#[test]
fn intermediate_library_versions_retain_ordered_metadata_and_external_files() -> TestResult {
    use reference_application::{SearchFilter, SearchRequest, SearchSort};
    for version in 5..=7 {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sample.sqlite3");
        let db = Connection::open(&path)?;
        db.pragma_update(None, "application_id", APP_ID)?;
        db.pragma_update(None, "user_version", version)?;
        for schema in [
            include_str!("../src/schema.sql"),
            include_str!("../src/labels.sql"),
            include_str!("../src/trash.sql"),
            include_str!("../src/work_details.sql"),
            include_str!("../src/work_metadata.sql"),
        ] {
            db.execute_batch(schema)?;
        }
        db.execute_batch(
            "INSERT INTO works(id,citation_key,kind,title,year) VALUES(42,'alpha','book','First',2024);
             INSERT INTO authors VALUES(42,0,'Doe','Jo',NULL);
             INSERT INTO work_metadata VALUES(42,0,'affiliation','Lab',0);
             INSERT INTO work_metadata VALUES(42,1,'keyword','Topic',NULL);"
        )?;
        if version >= 6 {
            db.execute_batch(include_str!("../src/search_index.sql"))?;
            if version == 6 {
                // Older libraries can lack indexes. Version 7 exercises a
                // complete schema with a stale normalization revision.
                db.execute_batch(
                    "DROP INDEX search_sort_title; DROP INDEX search_sort_year;
                     DROP INDEX search_doi_idx; DROP INDEX search_pmid_idx;",
                )?;
            }
            db.execute_batch(
                "INSERT INTO search_index(id,title) VALUES(42,'first');
                 DELETE FROM search_dirty;
                 INSERT INTO search_state VALUES(1,1);",
            )?;
        }
        let file = dir.path().join("file.pdf");
        let bytes = b"%PDF-1.7\n";
        if version == 7 {
            db.execute_batch(include_str!("../src/attachments.sql"))?;
            std::fs::write(&file, bytes)?;
            db.execute(
                "INSERT INTO attachments(work_id,mode,role,name,path,sha256)
                       VALUES(42,'external','main','file.pdf',?1,lower(hex(zeroblob(32))))",
                [file.to_str().ok_or("path")?],
            )?;
        }
        drop(db);
        let mut store = SqliteStore::open(&path)?;
        assert!(!store.verify_search_index()?);
        if version == 7 {
            let files = store.attachments(ReferenceId(42))?;
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].path, file);
            assert_eq!(std::fs::read(&file)?, bytes);
        }
        let mut library = Library::new(store);
        let page = library.search(SearchRequest {
            filter: SearchFilter::Advanced("affiliation:lab AND keyword:topic"),
            sort: SearchSort::YearDescending,
            limit: 1,
            offset: 0,
            generation: 1,
        })?;
        assert_eq!(page.records.len(), 1);
        let found = &page.records[0];
        assert_eq!(found.id, ReferenceId(42));
        assert_eq!(found.citation_key.as_str(), "alpha");
        assert_eq!(found.bibliography.metadata[0].author, Some(0));
        let backup = Connection::open(
            dir.path()
                .join(format!("sample.sqlite3.v{version}.sqlite3")),
        )?;
        assert_eq!(self::version(&backup)?, version);
    }
    Ok(())
}

#[test]
fn selection_never_initializes_a_missing_or_empty_database() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("selected.sqlite3");
    assert!(SqliteStore::open_existing(&path).is_err());
    assert!(!path.exists());
    std::fs::write(&path, [])?;
    assert!(SqliteStore::open_existing(&path).is_err());
    assert_eq!(std::fs::metadata(&path)?.len(), 0);
    drop(SqliteStore::open(&path)?);
    drop(SqliteStore::open_existing(&path)?);
    Ok(())
}

#[test]
fn v8_issues_one_public_id_per_work_without_rewriting_source_keys() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("refs.db");
    let db = Connection::open(&path)?;
    for script in [
        include_str!("../src/schema.sql"),
        include_str!("../src/labels.sql"),
        include_str!("../src/trash.sql"),
        include_str!("../src/work_details.sql"),
        include_str!("../src/work_metadata.sql"),
        include_str!("../src/search_index.sql"),
        include_str!("../src/attachments.sql"),
        include_str!("../src/transfer.sql"),
    ] {
        db.execute_batch(script)?;
    }
    db.pragma_update(None, "application_id", APP_ID)?;
    db.pragma_update(None, "user_version", 8)?;
    db.execute(
        "INSERT INTO works(citation_key,kind,title) VALUES (?1,'book','Original')",
        ["\u{5c71}\u{7530}2024"],
    )?;
    drop(db);
    let store = SqliteStore::open(&path)?;
    let db = Connection::open(&path)?;
    assert_eq!(version(&db)?, CURRENT_VERSION);
    let first: Vec<u8> =
        db.query_row("SELECT token FROM citation_ids WHERE work_id=1", [], |r| {
            r.get(0)
        })?;
    assert_eq!(first.len(), 16);
    assert_eq!(
        version(&Connection::open(dir.path().join("refs.db.v8.sqlite3"))?)?,
        8
    );
    assert!(
        db.execute("UPDATE citation_ids SET token=randomblob(16)", [])
            .is_err()
    );
    assert!(db.execute("DELETE FROM citation_ids", []).is_err());
    for column in ["id", "rowid", "oid", "_rowid_"] {
        assert!(
            db.execute(&format!("UPDATE works SET {column}=9 WHERE id=1"), [])
                .is_err()
        );
    }
    assert!(
        db.execute("INSERT OR REPLACE INTO citation_ids(work_id) VALUES(1)", [])
            .is_err()
    );
    db.execute("INSERT INTO works(citation_key,kind,title) VALUES ('q266d8055c0b1dd795','book','Different')",[])?;
    let second: Vec<u8> =
        db.query_row("SELECT token FROM citation_ids WHERE work_id=2", [], |r| {
            r.get(0)
        })?;
    assert_ne!(first, second);
    drop(db);
    let snapshot = dir.path().join("full");
    store.full_backup_reviewed(&snapshot, &store.review_backup()?, |_, _| {})?;
    let restored = SqliteStore::restore_from(&snapshot, dir.path().join("restored"))?;
    let db = Connection::open(restored.database)?;
    assert_eq!(
        db.query_row("SELECT token FROM citation_ids WHERE work_id=1", [], |r| {
            r.get::<_, Vec<u8>>(0)
        })?,
        first
    );
    assert_eq!(
        db.query_row("SELECT citation_key FROM works WHERE id=1", [], |r| r
            .get::<_, String>(0))?,
        "\u{5c71}\u{7530}2024"
    );
    Ok(())
}

fn version_nine(path: &Path) -> TestResult<Connection> {
    let db = Connection::open(path)?;
    for script in [
        include_str!("../src/schema.sql"),
        include_str!("../src/labels.sql"),
        include_str!("../src/trash.sql"),
        include_str!("../src/work_details.sql"),
        include_str!("../src/work_metadata.sql"),
        include_str!("../src/search_index.sql"),
        include_str!("../src/attachments.sql"),
        include_str!("../src/transfer.sql"),
        include_str!("../src/citation_ids.sql"),
    ] {
        db.execute_batch(script)?;
    }
    db.pragma_update(None, "application_id", APP_ID)?;
    db.pragma_update(None, "user_version", 9)?;
    db.execute(
        "INSERT INTO works(citation_key,kind,title) VALUES ('trial','book','Trial')",
        [],
    )?;
    Ok(db)
}

#[test]
fn v9_retains_public_ids_and_backs_up_before_installing_research() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let db = version_nine(&path)?;
    let token = |db: &Connection| {
        db.query_row(
            "SELECT token FROM citation_ids WHERE work_id=1",
            [],
            |row| row.get::<_, Vec<u8>>(0),
        )
    };
    let original = token(&db)?;
    drop(db);
    drop(SqliteStore::open_existing(&path)?);
    let db = Connection::open(&path)?;
    assert_eq!(version(&db)?, CURRENT_VERSION);
    assert_eq!(token(&db)?, original);
    assert!(!db.prepare("SELECT 1 FROM research_projects")?.exists([])?);
    let previous = Connection::open(dir.path().join("library.sqlite.v9.sqlite3"))?;
    assert_eq!(version(&previous)?, 9);
    assert_eq!(token(&previous)?, original);
    assert!(previous.prepare("SELECT 1 FROM research_projects").is_err());
    db.execute("DROP TABLE research_events", [])?;
    assert!(matches!(
        SqliteStore::open_existing(&path),
        Err(reference_storage::StorageError::UnsupportedSchema(
            CURRENT_VERSION
        ))
    ));
    Ok(())
}

#[test]
fn v9_does_not_replace_foreign_research_tables() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let db = version_nine(&path)?;
    db.execute_batch("CREATE TABLE research_events(id); INSERT INTO research_events VALUES (42);")?;
    assert!(SqliteStore::open_existing(&path).is_err());
    assert_eq!(version(&db)?, 9);
    assert!(db.prepare("SELECT 1 FROM research_projects").is_err());
    assert!(
        db.prepare("SELECT 1 FROM research_events WHERE id=42")?
            .exists([])?
    );
    Ok(())
}

#[test]
fn v9_full_archive_restores_offline_and_enrolls_the_original_report_with_its_pdf() -> TestResult {
    use reference_domain::research::{ProjectSpec, ReportId};
    use reference_storage::{AttachmentMode, AttachmentRole};

    const PDF: &[u8] = b"%PDF-1.7\ntrial data\n%%EOF\n";
    let source = tempfile::tempdir()?;
    let path = source.path().join("live.sqlite3");
    let db = version_nine(&path)?;
    let report = ReportId(db.query_row(
        "SELECT token FROM citation_ids WHERE work_id=1",
        [],
        |r| r.get(0),
    )?);
    drop(db);
    let mut store = SqliteStore::open_existing(&path)?;
    let pdf = source.path().join("trial.pdf");
    std::fs::write(&pdf, PDF)?;
    let attached = store.attach(
        ReferenceId(1),
        &pdf,
        AttachmentRole::Main,
        AttachmentMode::Managed,
    )?;
    // Opening a writer installs the current schema. Restore the fixture's v9 schema before
    // capture, keeping the actual managed copy, digest and backup lineage.
    Connection::open(&path)?.execute_batch(
        "DROP TABLE research_appraisal_sources; DROP TABLE research_appraisals;
         DROP TABLE review_decisions; DROP TABLE review_records; DROP TABLE review_batches;
         DROP TABLE research_evidence; DROP TABLE pdf_fts; DROP TABLE pdf_pages; DROP TABLE pdf_index;
         DROP TABLE research_observation_revisions;
         DROP TABLE research_views; DROP TABLE research_cells; DROP TABLE research_fields;
         DROP TABLE research_events; DROP TABLE research_projects; PRAGMA user_version=9;",
    )?;
    let dir = tempfile::tempdir()?;
    let archive = dir.path().join("archive");
    let backup = store.full_backup(&archive, false, |_, _| {})?;
    drop(store);
    source.close()?;
    assert_eq!(SqliteStore::verify_backup(&archive)?.managed, 1);

    let target = dir.path().join("restored");
    let copy = SqliteStore::restore_from(&archive, &target)?;
    assert_eq!(version(&Connection::open(&copy.database)?)?, 9);
    let mut lib = Library::new(SqliteStore::open_existing(&copy.database)?);
    assert_eq!(
        version(&Connection::open(&copy.database)?)?,
        CURRENT_VERSION
    );
    let spec = ProjectSpec::new("Trials", "Eligibility").ok_or("invalid project")?;
    let project = lib.create_research_project(spec)?;
    assert_eq!(lib.add_reports(project.id, &[report])?, 1);
    let rows = lib.research_rows(project.id, None, 1)?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].latest.report, report);
    assert_eq!(rows[0].work, attached.work_id);
    let files = SqliteStore::open_existing(&copy.database)?.attachments(rows[0].work)?;
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].mode, AttachmentMode::Managed);
    assert_eq!(files[0].sha256, attached.sha256);
    assert!(files[0].path.starts_with(&target));
    assert_eq!(std::fs::read(&files[0].path)?, PDF);
    let archived =
        Connection::open_with_flags(&backup.database, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    assert_eq!(version(&archived)?, 9);
    SqliteStore::verify_backup(&archive)?;
    Ok(())
}

#[test]
fn v10_upgrade_preserves_research_events_before_adding_worksheets() -> TestResult {
    use reference_domain::research::{ProjectId, ReportId, ResearchAction};
    use reference_domain::worksheet::{FieldKind, FieldSpec};

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("live");
    let db = version_nine(&path)?;
    db.execute_batch(include_str!("../src/research.sql"))?;
    db.pragma_update(None, "user_version", 10)?;
    let project = ProjectId(db.query_row(
        "INSERT INTO research_projects(name,objective) VALUES('Prior','') RETURNING id",
        [],
        |r| r.get(0),
    )?);
    let report = ReportId(db.query_row(
        "INSERT INTO research_events(project_id,token,action,note)
         SELECT ?1,token,'join','' FROM citation_ids WHERE work_id=1 RETURNING token",
        [project.0],
        |r| r.get(0),
    )?);
    drop(db);
    let mut lib = Library::new(SqliteStore::open_existing(&path)?);
    assert_eq!(version(&Connection::open(&path)?)?, CURRENT_VERSION);
    assert_eq!(
        lib.research_history(project, report)?[0].action,
        ResearchAction::Joined
    );
    assert!(lib.research_fields(project)?.is_empty());
    assert!(lib.research_views(project)?.is_empty());
    let field = lib.save_research_field(project, None, FieldSpec::new("N", FieldKind::Number))?;
    assert_eq!(lib.research_fields(project)?, [field]);
    let old = Connection::open(dir.path().join("live.v10.sqlite3"))?;
    assert_eq!(version(&old)?, 10);
    assert!(old.prepare("SELECT 1 FROM research_fields").is_err());
    assert!(
        old.prepare("SELECT 1 FROM research_events WHERE project_id=?1 AND token=?2")?
            .exists((project.0, report.0))?
    );
    Ok(())
}

#[test]
fn v13_installs_review_history_without_reclassifying_primary_decisions() -> TestResult {
    use reference_application::{ResearchStore, ReviewStore};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("review.sqlite");
    let db = version_nine(&path)?;
    for script in [
        include_str!("../src/research.sql"),
        include_str!("../src/worksheet.sql"),
        include_str!("../src/pdf_index.sql"),
        include_str!("../src/evidence.sql"),
    ] {
        db.execute_batch(script)?;
    }
    db.execute_batch(
        "PRAGMA user_version = 13;
         INSERT INTO research_projects(name,objective) VALUES ('Earlier','');
         INSERT INTO research_events(project_id,token,action,note)
           SELECT id,token,'include','Primary' FROM research_projects,citation_ids;",
    )?;
    drop(db);
    let upgraded = SqliteStore::open_existing(&path)?;
    let id = upgraded.projects()?[0].id;
    let review = upgraded.review(id)?;
    assert_eq!(review, Default::default());
    let flow = review.flow(&upgraded.members(id, None, 1)?);
    assert_eq!(flow.full_pending.len(), 1);
    assert_eq!(flow.manual.len(), 1);
    assert!(flow.included.is_empty());
    assert_eq!(version(&Connection::open(&path)?)?, CURRENT_VERSION);
    let original = Connection::open(dir.path().join("review.sqlite.v13.sqlite3"))?;
    assert_eq!(version(&original)?, 13);
    assert!(original.prepare("SELECT 1 FROM review_batches").is_err());
    Ok(())
}

#[test]
fn v15_preserves_existing_layouts_and_does_not_reuse_deleted_ids() -> TestResult {
    use reference_application::{ResearchStore, WorksheetStore};
    use reference_domain::worksheet::{ViewKind, ViewSpec};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("research");
    let db = version_nine(&path)?;
    for step in [
        include_str!("../src/research.sql"),
        include_str!("../src/worksheet.sql"),
        include_str!("../src/pdf_index.sql"),
        include_str!("../src/evidence.sql"),
        include_str!("../src/review.sql"),
        include_str!("../src/appraisal.sql"),
    ] {
        db.execute_batch(step)?;
    }
    db.execute_batch(r#"
        PRAGMA user_version=15;
        INSERT INTO research_projects(name,objective) VALUES('Trial','');
        INSERT INTO research_views(id,project_id,revision,name,kind,filter,layout)
          SELECT 3,id,7,'Current','board','sleep','{"columns":[[0,310]],"sort":[],"group":null}' FROM research_projects;
        INSERT INTO research_views SELECT 21,project_id,1,'Gone',kind,filter,layout FROM research_views;
        DELETE FROM research_views WHERE id=21;
    "#)?;
    drop(db);
    let mut store = SqliteStore::open_existing(&path)?;
    let id = store.projects()?[0].id;
    let previous = store.views(id)?;
    assert_eq!(previous[0].id.0, 3);
    assert_eq!(previous[0].revision, 7);
    assert_eq!(previous[0].spec.filter, "sleep");
    let mut all = previous;
    for kind in [
        ViewKind::Gallery,
        ViewKind::Network,
        ViewKind::Map,
        ViewKind::Themes,
        ViewKind::Duplicates,
        ViewKind::Priority,
    ] {
        let mut spec = ViewSpec::new(&format!("{kind:?}"), kind);
        spec.filter = "sleep".into();
        let saved = store.save_view(id, None, spec)?;
        assert!(saved.id.0 > 21);
        all.push(saved);
    }
    let backup = dir.path().join("backup");
    store.automatic_backup(&backup)?;
    drop(store);
    let restored = SqliteStore::restore_from(&backup, dir.path().join("copy"))?;
    for file in [&path, &restored.database] {
        assert_eq!(SqliteStore::open_existing(file)?.views(id)?, all);
    }
    let old = Connection::open(dir.path().join("research.v15.sqlite3"))?;
    assert_eq!(version(&old)?, 15);
    assert_eq!(
        old.query_row("SELECT COUNT(*) FROM research_views", [], |r| r
            .get::<_, i64>(0))?,
        1
    );
    Ok(())
}

#[test]
fn v16_versions_existing_observations_without_losing_their_sources() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("research");
    let db = version_nine(&path)?;
    for step in [
        include_str!("../src/research.sql"),
        include_str!("../src/worksheet.sql"),
        include_str!("../src/pdf_index.sql"),
        include_str!("../src/evidence.sql"),
        include_str!("../src/review.sql"),
        include_str!("../src/appraisal.sql"),
        include_str!("../src/analysis_views.sql"),
    ] {
        db.execute_batch(step)?;
    }
    db.execute_batch(
        "PRAGMA user_version=16;
         INSERT INTO research_projects(name,objective) VALUES('Study','');
         INSERT INTO research_events(project_id,token,action,note)
           SELECT id,token,'join','' FROM research_projects,citation_ids;
         INSERT INTO research_fields(project_id,name,kind,unit,choices,description,position,hidden)
           SELECT id,'N','number','','[]','',0,0 FROM research_projects;
         INSERT INTO research_cells SELECT project_id,token,id,'value','120'
           FROM research_fields,citation_ids;
         INSERT INTO research_evidence(project_id,token,field_id,attachment_id,name,digest,revision,page,quote)
           SELECT project_id,token,field_id,1,'missing.pdf',lower(hex(zeroblob(32))),1,2,''
           FROM research_cells;",
    )?;
    drop(db);
    let lib = Library::new(SqliteStore::open_existing(&path)?);
    let id = lib.research_projects()?[0].id;
    let member = &lib.research_rows(id, None, 1)?[0].latest;
    assert_eq!(lib.research_evidence(member)?[0].source.page, 2);
    let db = Connection::open(&path)?;
    assert_eq!(
        db.query_row(
            "SELECT revision FROM research_observation_revisions",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        1
    );
    assert_eq!(version(&db)?, CURRENT_VERSION);
    let old = Connection::open(dir.path().join("research.v16.sqlite3"))?;
    assert_eq!(version(&old)?, 16);
    assert!(
        old.prepare("SELECT 1 FROM research_observation_revisions")
            .is_err()
    );
    Ok(())
}
