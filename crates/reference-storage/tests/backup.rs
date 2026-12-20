mod support;

use reference_application::{ReferenceStore, TrashStore};
use reference_domain::{CitationKey, ReferenceId};
use reference_storage::{AttachmentMode as Mode, AttachmentRole as Role, SqliteStore};
use rusqlite::Connection;
use std::fs;
use support::{TestResult, fixtures};

const PDF: &[u8] = b"%PDF-1.6\ncontent\n%%EOF\n";

#[test]
fn separate_restore_preserves_wal_trash_ordered_files_settings_and_missing_links() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let db = root.join("data.db");
    let mut store = SqliteStore::open(&db)?;
    let writer = Connection::open(&db)?;
    writer.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")?;
    let paper = root.join("main.pdf");
    fs::write(&paper, PDF)?;
    for fixture in fixtures()? {
        let key = CitationKey::new(fixture.id.clone()).ok_or("invalid key")?;
        let work = store
            .insert(&key, &fixture.bibliography())?
            .ok_or("key used")?;
        store.attach(work, &paper, Role::Main, Mode::Managed)?;
    }
    store.attach(ReferenceId(1), &paper, Role::Supplement, Mode::External)?;
    store.import_attachment(ReferenceId(2), root, "absent.pdf", Role::Supplement)?;
    store.move_to_trash(&[ReferenceId(3)])?;
    let active = store.list()?;
    for suffix in ["editor-settings", "list-settings"] {
        fs::write(root.join(format!("data.db.{suffix}")), suffix)?;
    }
    let backup = root.join("backup");
    fs::create_dir(&backup)?;
    let record = store.backup_to(&backup)?;
    assert_eq!(
        (
            record.works,
            record.managed,
            record.external,
            record.missing
        ),
        (3, 3, 1, 1)
    );
    assert_eq!(
        fs::read_dir(backup.join("library.sqlite3.files"))?.count(),
        3
    );
    assert!(!fs::read_to_string(backup.join("manifest.json"))?.contains("main.pdf"));
    drop((store, writer));
    fs::remove_file(paper)?;
    let dest = root.join("new");
    let restored = SqliteStore::restore_from(&backup, &dest)?;
    assert_eq!(
        (
            restored.works,
            restored.managed,
            restored.external,
            restored.missing
        ),
        (3, 3, 1, 2)
    );
    let reopened = SqliteStore::open(&restored.database)?;
    assert_eq!(reopened.list()?, active);
    for i in 1..=3 {
        let files = reopened.attachments(ReferenceId(i))?;
        assert!(files[0].path.starts_with(&dest));
        assert_eq!(fs::read(&files[0].path)?, PDF);
        if i < 3 {
            assert!(files[1].missing);
        }
    }
    for suffix in ["editor-settings", "list-settings"] {
        assert_eq!(
            fs::read_to_string(dest.join(format!("library.sqlite3.{suffix}")))?,
            suffix
        );
    }
    Ok(())
}

#[test]
fn no_overwrite_and_broken_snapshots_never_publish_partial_libraries() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut store = SqliteStore::open(root.join("data.db"))?;
    let [fixture, _, _] = fixtures()?;
    let key = CitationKey::new(fixture.id.clone()).ok_or("invalid key")?;
    let work = store
        .insert(&key, &fixture.bibliography())?
        .ok_or("missing work")?;
    let source = root.join("doc.pdf");
    fs::write(&source, PDF)?;
    let file = store.attach(work, &source, Role::Main, Mode::Managed)?;
    let backup = root.join("backup");
    let snap = store.backup_to(&backup)?;
    assert!(store.backup_to(&backup).is_err());
    assert!(SqliteStore::restore_from(&backup, root).is_err());
    assert_eq!(fs::read(&source)?, PDF);
    let dest = root.join("restored");
    fs::create_dir(&dest)?;
    let pdf = backup
        .join("library.sqlite3.files")
        .join(file.path.file_name().ok_or("missing name")?);
    for path in [&pdf, &snap.database, &backup.join("manifest.json")] {
        let before = fs::read(path)?;
        fs::write(path, b"damaged")?;
        assert!(SqliteStore::restore_from(&backup, &dest).is_err());
        assert_eq!(fs::read_dir(&dest)?.count(), 0);
        fs::write(path, before)?;
    }
    fs::write(&file.path, b"%PDF-1.6\nchanged\n%%EOF")?;
    assert!(store.backup_to(&dest).is_err());
    assert_eq!(fs::read_dir(&dest)?.count(), 0);
    SqliteStore::restore_from(backup, &dest)?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn linked_backup_contents_cannot_be_read_through_the_manifest() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut store = SqliteStore::open(root.join("data.db"))?;
    fs::write(root.join("data.db.list-settings"), b"test")?;
    let backup = root.join("backup");
    store.backup_to(&backup)?;
    let list = backup.join("library.sqlite3.list-settings");
    fs::remove_file(&list)?;
    std::os::unix::fs::symlink(root.join("data.db.list-settings"), list)?;
    assert!(SqliteStore::restore_from(backup, root.join("new")).is_err());
    Ok(())
}
