mod support;

use reference_application::{ReferenceStore, TrashStore};
use reference_domain::{CitationKey, ReferenceId};
use reference_storage::{AttachmentMode as Mode, AttachmentRole as Role, SqliteStore};
use rusqlite::Connection;
use std::fs;
use support::{TestResult, fixtures};

const PDF: &[u8] = b"%PDF-1.6\ncontent\n%%EOF\n";

#[test]
fn review_includes_each_external_and_missing_attachment_once_in_citation_order() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("data.db");
    let mut store = SqliteStore::open(&db)?;
    let [fixture, _, _] = fixtures()?;
    let mut register = |name: &str| -> TestResult<ReferenceId> {
        let key = CitationKey::new(name).ok_or("invalid key")?;
        Ok(store
            .insert(&key, &fixture.bibliography())?
            .ok_or("key used")?)
    };
    let second = register("Zulu")?;
    let first = register("Alpha")?;
    let source = root.join("source.pdf");
    let lost = root.join("lost.pdf");
    fs::write(&source, PDF)?;
    fs::write(&lost, PDF)?;
    let copy = store.attach(second, &source, Role::Main, Mode::Managed)?;
    let link = store.attach(second, &source, Role::Other, Mode::External)?;
    let broken = store.attach(first, &lost, Role::Main, Mode::External)?;
    let missing = store.import_attachment(first, root, "unknown.pdf", Role::Supplement)?;
    store.move_to_trash(&[second])?;
    fs::remove_file(&lost)?;
    let review = store.attachment_review()?;
    assert_eq!(review.len(), 3);
    assert_eq!(review[0].citation_key.as_str(), "Alpha");
    assert_eq!(review[0].file.id, broken.id);
    assert!(review[0].file.missing && !review[0].in_trash);
    assert_eq!(review[1].file, missing);
    assert_eq!(review[2].citation_key.as_str(), "Zulu");
    assert_eq!(review[2].file, link);
    assert!(review[2].in_trash);

    fs::write(&lost, PDF)?;
    fs::remove_file(&copy.path)?;
    let review = store.attachment_review()?;
    assert_eq!(review.len(), 4);
    assert!(!review[0].file.missing);
    assert_eq!(review[2].file.id, copy.id);
    assert!(review[2].file.missing);
    Connection::open(db)?.execute(
        "UPDATE attachments SET path='../outside.pdf' WHERE id=?1",
        [broken.id],
    )?;
    assert!(store.attachment_review().is_err());
    Ok(())
}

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
    fs::write(root.join("data.db.library.toml"), "version = 1")?;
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
        fs::read_to_string(dest.join("library.toml"))?,
        "version = 1"
    );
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

#[test]
fn reviewed_legacy_restore_forks_only_the_published_copy_on_each_round_trip() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let home = root.join("home");
    fs::create_dir(&home)?;
    let db = home.join("library.sqlite3");
    let mut original = SqliteStore::open(&db)?;
    let first = SqliteStore::retention_identity(&db)?;
    let archive = root.join("archive");
    let snap = original.backup_to(&archive)?;
    let image = fs::read(&snap.database)?;
    let options = reference_storage::RestoreOptions::default();
    let review = SqliteStore::review_restore(&archive, &options)?;
    assert!(SqliteStore::restore_reviewed(&archive, &home, &options, &review).is_err());
    assert_eq!(SqliteStore::retention_identity(&db)?, first);
    drop(original);
    fs::rename(&home, root.join("prior"))?;
    SqliteStore::restore_reviewed(&archive, &home, &options, &review)?;
    let second = SqliteStore::retention_identity(&db)?;
    assert_ne!(first, second);
    assert_eq!(image, fs::read(&snap.database)?);
    let moved = root.join("moved");
    SqliteStore::open_existing(&db)?.backup_to(&moved)?;
    fs::rename(&home, root.join("intermediate"))?;
    SqliteStore::restore_from(&moved, &home)?;
    let third = SqliteStore::retention_identity(&db)?;
    assert_ne!(second, third);
    assert_ne!(first, third);
    Ok(())
}
