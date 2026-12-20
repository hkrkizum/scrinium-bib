use std::path::Path;

use reference_application::Library;
use reference_domain::{Author, ReferenceId};
use reference_storage::SqliteStore;
use rusqlite::Connection;

const APP_ID: i32 = i32::from_be_bytes(*b"SBIB");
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

#[test]
fn a_new_library_starts_at_v2_without_a_backup() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("new.sqlite");
    drop(SqliteStore::open(&path)?);
    let db = Connection::open(&path)?;
    assert_eq!(version(&db)?, 2);
    assert!(!dir.path().join("new.sqlite.v1.sqlite3").exists());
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
    assert_eq!(version(&writer)?, 2);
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
    assert_eq!(Library::new(SqliteStore::open(&restored)?).list()?, records);
    assert_eq!(Library::new(SqliteStore::open(&path)?).list()?, records);
    assert_eq!(std::fs::read(backup)?, original_backup);
    assert!(!dir.path().join("works.sqlite.v1.1.sqlite3").exists());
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
    // A pre-existing index name collides after both v2 tables have been created.
    db.execute_batch("CREATE INDEX work_labels_by_label ON works(title)")?;
    assert!(SqliteStore::open(&path).is_err());
    assert_eq!(version(&db)?, 1);
    assert!(
        !db.prepare("SELECT 1 FROM sqlite_schema WHERE name IN ('labels', 'work_labels')")?
            .exists([])?
    );
    let first = dir.path().join("retry.db.v1.sqlite3");
    let original = std::fs::read(&first)?;
    db.execute_batch("DROP INDEX work_labels_by_label")?;
    assert_eq!(Library::new(SqliteStore::open(&path)?).list()?.len(), 1);
    assert_eq!(version(&db)?, 2);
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
    assert_eq!(version(&Connection::open(path)?)?, 2);
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 2);
    Ok(())
}
