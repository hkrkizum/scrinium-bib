mod support;

use std::{fs, path::Path};

use reference_application::{ReferenceStore, TrashStore};
use reference_domain::{CitationKey, ReferenceId};
use reference_storage::{AttachmentMode as Mode, AttachmentRole as Role, SqliteStore};
use support::{TestResult, fixtures};

const FIRST: &[u8] = b"%PDF-1.7\nfirst\n%%EOF";
const LINK: &[u8] = b"%PDF-1.6\nsecond\n%%EOF";

fn library(root: &Path) -> TestResult<SqliteStore> {
    let mut store = SqliteStore::open(root.join("library.sqlite3"))?;
    let [sample, _, _] = fixtures()?;
    let mut work = sample.bibliography();
    work.title = r#"A <script>alert("oops")</script> & sample"#.into();
    let key = CitationKey::new(sample.id).ok_or("invalid key")?;
    let id = store.insert(&key, &work)?.ok_or("duplicate key")?;
    fs::write(root.join("external.pdf"), LINK)?;
    fs::write(root.join("owned.pdf"), FIRST)?;
    store.attach(id, root.join("owned.pdf"), Role::Main, Mode::Managed)?;
    store.attach(
        id,
        root.join("external.pdf"),
        Role::Supplement,
        Mode::External,
    )?;
    fs::write(root.join("library.toml"), b"version = 1")?;
    fs::write(root.join("library.sqlite3.list-settings"), b"settings")?;
    store.move_to_trash(&[id])?;
    Ok(store)
}

#[test]
fn reminder_reads_coverage_without_snapshot_settings_or_a_writer_lock() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let db = root.join("library.sqlite3");
    assert!(SqliteStore::backup_reminder(&db).is_err());
    assert!(!db.exists());
    let mut store = library(root)?;
    let [_, sample, _] = fixtures()?;
    let work = sample.bibliography();
    let key = CitationKey::new(sample.id).ok_or("invalid key")?;
    let id = store.insert(&key, &work)?.ok_or("duplicate")?;
    store.import_attachment(id, root, "absent.pdf", Role::Main)?;
    let copy = store.attach(id, root.join("owned.pdf"), Role::Other, Mode::Managed)?;
    fs::remove_file(copy.path)?;
    let preflight = store.backup_preflight()?;
    // Reminder coverage uses neither settings nor any new snapshot image.
    fs::remove_file(root.join("library.toml"))?;
    fs::create_dir(root.join("library.toml"))?;
    assert!(store.backup_preflight().is_err());
    let writer = rusqlite::Connection::open(&db)?;
    writer.execute_batch("BEGIN IMMEDIATE; DELETE FROM trash;")?;
    let stats = SqliteStore::backup_reminder(&db)?;
    assert_eq!((stats.works, stats.trashed), (2, 1));
    assert_eq!((stats.managed, stats.external, stats.missing), (3, 1, 2));
    assert_eq!(stats.bytes, preflight.bytes);
    assert_eq!(stats.pdf_hashes, preflight.pdf_hashes);
    assert_eq!(stats.pdf_sizes, preflight.pdf_sizes);
    assert_eq!(stats.database_bytes, 0);
    assert!(stats.fingerprint.is_empty());
    fs::remove_file(root.join("external.pdf"))?;
    let offline = SqliteStore::backup_reminder(&db)?;
    assert_eq!((offline.external, offline.missing), (1, 3));
    assert_eq!(offline.pdf_hashes, stats.pdf_hashes);
    assert_eq!(offline.bytes, FIRST.len() as u64);
    assert_eq!(offline.pdf_sizes, [FIRST.len() as u64, 0, 0]);
    Ok(())
}

#[test]
fn full_snapshot_saves_external_pdfs_and_offline_catalog_including_trash() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let store = library(root)?;
    let stats = store.backup_preflight()?;
    assert_eq!(
        (
            stats.works,
            stats.trashed,
            stats.managed,
            stats.external,
            stats.missing
        ),
        (1, 1, 1, 1, 0)
    );
    assert_eq!(stats.bytes, (FIRST.len() + LINK.len()) as u64);
    let full = root.join("snapshot");
    let progress = std::cell::Cell::new((0, 0));
    store.full_backup(&full, false, |n, total| progress.set((n, total)))?;
    assert_eq!(progress.get(), (2, 2));
    let info = SqliteStore::verify_backup(&full)?;
    assert_eq!(stats.fingerprint, info.fingerprint);
    assert_eq!(info, SqliteStore::backup_info(&full)?);
    assert!(!info.partial && !info.automatic);
    assert!(full.join("library.toml").is_file());
    let html = fs::read_to_string(full.join("README.html"))?;
    assert!(html.contains("study2024a") && html.contains("attachments/"));
    assert!(!html.contains("<script>alert") && !html.contains(root.to_string_lossy().as_ref()));
    assert!(html.contains(r#"<link rel="icon" href="data:image/svg+xml,"#));
    assert!(html.contains("img-src data:") && html.contains("default-src 'none'"));
    assert!(html.contains("%2300468B") && !html.contains("{icon}"));
    let manifest = fs::read_to_string(full.join("manifest.json"))?;
    assert!(manifest.contains("external.pdf"));
    fs::remove_file(root.join("external.pdf"))?;
    let dest = root.join("restored");
    let report = SqliteStore::restore_snapshot(&full, &dest, &Default::default())?;
    assert_eq!((report.managed, report.external, report.missing), (2, 0, 0));
    let restored = SqliteStore::open(report.database)?;
    let files = restored.attachments(ReferenceId(1))?;
    assert!(
        files
            .iter()
            .all(|f| f.mode == Mode::Managed && f.path.starts_with(&dest))
    );
    assert_eq!(fs::read(&files[0].path)?, FIRST);
    assert_eq!(fs::read(&files[1].path)?, LINK);
    assert_eq!(fs::read(dest.join("library.toml"))?, b"version = 1");
    assert_eq!(
        fs::read(dest.join("library.sqlite3.list-settings"))?,
        b"settings"
    );
    Ok(())
}

#[test]
fn automatic_snapshots_exclude_pdf_bytes_and_require_a_matching_rescue_source() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let store = library(root)?;
    let auto = root.join("automatic");
    let full = root.join("full");
    store.automatic_backup(&auto)?;
    assert!(!auto.join("attachments").exists() && !auto.join("library.sqlite3.files").exists());
    let stats = SqliteStore::verify_backup(&auto)?;
    assert!(stats.automatic && !stats.partial);
    assert_eq!(stats.fingerprint, store.backup_preflight()?.fingerprint);
    assert_eq!(
        SqliteStore::restore_preflight(&auto, &Default::default())?.missing,
        2
    );
    let dest = root.join("new");
    assert!(SqliteStore::restore_snapshot(&auto, &dest, &Default::default()).is_err());
    assert!(!dest.exists());
    store.full_backup(&full, false, |_, _| {})?;
    let mut options = reference_storage::RestoreOptions {
        library: Some(root.join("library.sqlite3")),
        ..Default::default()
    };
    assert_eq!(SqliteStore::restore_preflight(&auto, &options)?.missing, 0);
    fs::remove_file(root.join("external.pdf"))?;
    assert_eq!(SqliteStore::restore_preflight(&auto, &options)?.missing, 1);
    options.rescue = Some(full);
    let restored = SqliteStore::restore_snapshot(&auto, &dest, &options)?;
    assert_eq!(restored.managed, 2);
    assert_eq!(
        fs::read(
            SqliteStore::open(restored.database)?.attachments(ReferenceId(1))?[1]
                .path
                .clone()
        )?,
        LINK
    );
    fs::write(auto.join("extra"), b"user file")?;
    assert!(SqliteStore::verify_backup(&auto).is_err());
    Ok(())
}

#[test]
fn changed_or_missing_pdfs_require_explicit_partial_consent_before_publication() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let store = library(root)?;
    let full = root.join("full");
    fs::write(root.join("external.pdf"), FIRST)?;
    assert_eq!(store.full_backup_preflight()?.missing, 1);
    assert!(store.full_backup(&full, false, |_, _| {}).is_err());
    assert!(!full.exists());
    fs::remove_file(root.join("external.pdf"))?;
    assert_eq!(store.backup_preflight()?.missing, 1);
    store.full_backup(&full, true, |_, _| {})?;
    let stats = SqliteStore::verify_backup(&full)?;
    assert!(stats.partial && !stats.automatic);
    assert_eq!(stats.missing, 1);
    let dest = root.join("restored");
    assert!(SqliteStore::restore_snapshot(&full, &dest, &Default::default()).is_err());
    let options = reference_storage::RestoreOptions {
        allow_partial: true,
        ..Default::default()
    };
    let report = SqliteStore::restore_snapshot(&full, &dest, &options)?;
    assert_eq!(report.missing, 1);
    let files = SqliteStore::open(report.database)?.attachments(ReferenceId(1))?;
    assert!(files[1].missing);
    assert_eq!(files[1].original_name, "external.pdf");
    Ok(())
}

#[test]
fn partial_snapshot_recovers_a_missing_pdf_from_its_own_verified_copy() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut store = SqliteStore::open(root.join("library.sqlite3"))?;
    let [sample, _, _] = fixtures()?;
    let key = CitationKey::new("copies").ok_or("key")?;
    let id = store.insert(&key, &sample.bibliography())?.ok_or("key")?;
    let source = root.join("article.pdf");
    fs::write(&source, FIRST)?;
    store.attach(id, &source, Role::Main, Mode::External)?;
    store.attach(id, &source, Role::Other, Mode::Managed)?;
    fs::remove_file(&source)?;

    let partial = root.join("partial");
    store.full_backup(&partial, true, |_, _| {})?;
    assert_eq!(SqliteStore::verify_backup(&partial)?.missing, 1);
    let options = Default::default();
    let review = SqliteStore::review_restore(&partial, &options)?;
    assert!(review.missing().is_empty());
    assert_eq!(review.copy_bytes(), 2 * FIRST.len() as u64);
    let dest = root.join("restored");
    let report = SqliteStore::restore_reviewed(&partial, &dest, &options, &review)?;
    assert_eq!((report.managed, report.external, report.missing), (2, 0, 0));
    let files = SqliteStore::open(report.database)?.attachments(id)?;
    assert_eq!(files.len(), 2);
    assert_ne!(files[0].path, files[1].path);
    for file in files {
        assert_eq!(file.mode, Mode::Managed);
        assert!(file.path.starts_with(&dest));
        assert_eq!(fs::read(file.path)?, FIRST);
    }
    Ok(())
}

#[test]
fn snapshot_releases_the_live_writer_before_copying_and_detects_wal_and_setting_changes()
-> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let store = library(root)?;
    let db = root.join("library.sqlite3");
    let writer = rusqlite::Connection::open(&db)?;
    writer.busy_timeout(std::time::Duration::ZERO)?;
    writer.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")?;
    let before = store.backup_preflight()?;
    let target = root.join("wal");
    store.full_backup(&target, false, |done, _| {
        if done == 1 {
            assert!(
                writer
                    .execute(
                        "INSERT INTO labels(kind,name) VALUES('tag','Concurrent')",
                        []
                    )
                    .is_ok()
            );
        }
    })?;
    let saved = SqliteStore::verify_backup(&target)?;
    assert_eq!(before.fingerprint, saved.fingerprint);
    let after = store.backup_preflight()?;
    assert_ne!(before.fingerprint, after.fingerprint);
    assert_eq!(after.fingerprint, store.backup_preflight()?.fingerprint);
    fs::write(root.join("library.toml"), "version = 2")?;
    assert_ne!(after.fingerprint, store.backup_preflight()?.fingerprint);
    let copy = SqliteStore::restore_from(&target, root.join("new"))?;
    let archived = rusqlite::Connection::open(copy.database)?;
    let count: i64 = archived.query_row("SELECT count(*) FROM labels", [], |r| r.get(0))?;
    assert_eq!(count, 0);
    Ok(())
}

#[test]
fn automatic_rescue_can_use_original_managed_files_after_live_database_is_lost() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let store = library(root)?;
    let target = root.join("auto");
    store.automatic_backup(&target)?;
    drop(store);
    let old = root.join("library.sqlite3");
    fs::remove_file(&old)?;
    let options = reference_storage::RestoreOptions {
        library: Some(old),
        allow_partial: true,
        ..Default::default()
    };
    let restored = SqliteStore::restore_snapshot(&target, &root.join("new"), &options)?;
    assert_eq!((restored.managed, restored.missing), (1, 1));
    let files = SqliteStore::open(restored.database)?.attachments(ReferenceId(1))?;
    assert_eq!(fs::read(&files[0].path)?, FIRST);
    assert!(files[1].missing);
    Ok(())
}

#[test]
fn verify_rejects_modified_files_and_relink_requires_exact_original() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let store = library(root)?;
    let target = root.join("full");
    store.full_backup(&target, false, |_, _| {})?;
    let options = reference_storage::RestoreOptions {
        relink: true,
        ..Default::default()
    };
    let report = SqliteStore::restore_snapshot(&target, &root.join("same"), &options)?;
    assert_eq!((report.managed, report.external), (1, 1));
    fs::write(root.join("external.pdf"), FIRST)?;
    let fallback = SqliteStore::restore_snapshot(&target, &root.join("changed"), &options)?;
    assert_eq!((fallback.managed, fallback.external), (2, 0));
    assert_eq!(fs::read(root.join("external.pdf"))?, FIRST);
    let dest = root.join("unused");
    for name in [
        "library.sqlite3",
        "library.toml",
        "library.sqlite3.list-settings",
        "README.html",
        "manifest.json",
        "attachments/study2024a/study2024a.pdf",
        "attachments/study2024a/study2024a_suppl_01.pdf",
    ] {
        let path = target.join(name);
        let original = fs::read(&path)?;
        fs::write(&path, b"changed")?;
        assert!(SqliteStore::verify_backup(&target).is_err(), "{name}");
        assert!(SqliteStore::restore_from(&target, &dest).is_err(), "{name}");
        assert!(!dest.exists());
        fs::write(path, original)?;
    }
    Ok(())
}

#[test]
fn zip_files_are_relative_portable_unique_and_roundtrip_without_overwrite() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut store = library(root)?;
    let [fixture, _, _] = fixtures()?;
    for key in ["../out", "CON", "STUDY2024A", "..\\out"] {
        let id = store
            .insert(
                &CitationKey::new(key).ok_or("key")?,
                &fixture.bibliography(),
            )?
            .ok_or("duplicate")?;
        store.attach(id, root.join("owned.pdf"), Role::Main, Mode::Managed)?;
    }
    let target = root.join("full");
    store.full_backup(&target, false, |_, _| {})?;
    let file = root.join("full.zip");
    SqliteStore::export_backup_zip(&target, &file)?;
    assert!(SqliteStore::export_backup_zip(&target, &file).is_err());
    let mut zip = zip::ZipArchive::new(fs::File::open(file)?)?;
    zip.validate_header_consistency()?;
    let mut seen = std::collections::BTreeSet::new();
    for name in zip.file_names() {
        let name = name?;
        assert!(seen.insert(name.to_ascii_lowercase()));
        assert!(
            !name.starts_with('/')
                && !name.contains("..")
                && !name.contains('\\')
                && !name.contains("/CON/")
        );
    }
    let extracted = root.join("extracted");
    zip.extract(&extracted)?;
    assert_eq!(
        SqliteStore::verify_backup(&target)?,
        SqliteStore::verify_backup(&extracted)?
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn verify_rejects_symlinks_even_when_the_bytes_match() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let store = library(root)?;
    for auto in [false, true] {
        let target = root.join(if auto { "automatic" } else { "manual" });
        if auto {
            store.automatic_backup(&target)?;
        } else {
            store.full_backup(&target, false, |_, _| {})?;
        }
        let name = if auto {
            "library.toml"
        } else {
            "attachments/study2024a"
        };
        let old = target.join(name);
        let moved = root.join(if auto { "settings" } else { "moved" });
        fs::rename(&old, &moved)?;
        std::os::unix::fs::symlink(&moved, &old)?;
        assert!(SqliteStore::verify_backup(&target).is_err());
        assert!(SqliteStore::restore_from(&target, root.join("restore")).is_err());
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn restoration_refuses_a_linked_destination_parent() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let store = library(root)?;
    let source = root.join("full");
    store.full_backup(&source, false, |_, _| {})?;
    let alias = root.join("alias");
    std::os::unix::fs::symlink(root, &alias)?;
    assert!(SqliteStore::restore_from(&source, alias.join("new")).is_err());
    assert!(!root.join("new").exists());
    Ok(())
}

#[test]
fn safe_non_ascii_keys_remain_readable_and_missing_imports_stay_relinkable() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut store = SqliteStore::open(root.join("data.sqlite"))?;
    let [fixture, _, _] = fixtures()?;
    let name = "\u{5c71}\u{7530}2026";
    let key = CitationKey::new(name).ok_or("bad key")?;
    let id = store
        .insert(&key, &fixture.bibliography())?
        .ok_or("duplicate")?;
    let paper = root.join("main.pdf");
    fs::write(&paper, FIRST)?;
    store.attach(id, &paper, Role::Main, Mode::Managed)?;
    store.import_attachment(id, root, "absent.pdf", Role::Supplement)?;
    let target = root.join("partial");
    assert!(store.full_backup(&target, false, |_, _| {}).is_err());
    store.full_backup(&target, true, |_, _| {})?;
    assert!(
        target
            .join(format!("attachments/{name}/{name}.pdf"))
            .is_file()
    );
    let options = reference_storage::RestoreOptions {
        allow_partial: true,
        ..Default::default()
    };
    let report = SqliteStore::restore_snapshot(&target, &root.join("new"), &options)?;
    let mut restored = SqliteStore::open(report.database)?;
    let missing = &restored.attachments(id)?[1];
    assert!(missing.missing);
    assert!(!restored.relink_attachment(missing.id, &paper)?.missing);
    Ok(())
}

#[test]
fn review041_partial_consent_does_not_cover_a_later_disconnection() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let store = library(root)?;
    let managed = store
        .attachments(ReferenceId(1))?
        .into_iter()
        .find(|a| a.mode == Mode::Managed)
        .ok_or("missing managed attachment")?;
    fs::rename(&managed.path, root.join("offline.pdf"))?;
    assert_eq!(store.full_backup_preflight()?.missing, 1);
    let target = root.join("snapshot");
    let result = store.full_backup(&target, true, |done, _| {
        if done == 1 {
            assert!(fs::rename(root.join("external.pdf"), root.join("removed.pdf")).is_ok());
        }
    });
    assert!(
        result.is_err(),
        "additional missing attachment was not approved"
    );
    assert!(!target.exists());
    Ok(())
}

#[test]
fn reviewed_missing_set_tracks_ids_even_when_counts_sizes_and_digests_match() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut store = SqliteStore::open(root.join("library.sqlite3"))?;
    let [fixture, _, _] = fixtures()?;
    let key = CitationKey::new("twins").ok_or("key")?;
    let id = store.insert(&key, &fixture.bibliography())?.ok_or("key")?;
    let first = root.join("first.pdf");
    let next = root.join("next.pdf");
    fs::write(&first, FIRST)?;
    fs::write(&next, FIRST)?;
    let a = store.attach(id, &first, Role::Main, Mode::External)?;
    let b = store.attach(id, &next, Role::Other, Mode::External)?;
    let auto = root.join("automatic");
    store.automatic_backup(&auto)?;
    let options = reference_storage::RestoreOptions {
        relink: true,
        allow_partial: true,
        ..Default::default()
    };
    fs::remove_file(&first)?;
    let backup = store.review_backup()?;
    let restore = SqliteStore::review_restore(&auto, &options)?;
    for review in [&backup, &restore] {
        assert_eq!(review.missing().len(), 1);
        let missing = &review.missing()[0];
        assert_eq!((missing.work_id, missing.id), (id.0, a.id));
        assert_eq!(missing.sha256, a.sha256);
        assert_eq!(missing.name, "first.pdf");
    }
    fs::rename(&next, &first)?;
    let changed = store.review_backup()?;
    assert_eq!(changed.stats(), backup.stats());
    assert_eq!(changed.missing()[0].id, b.id);
    assert_eq!(
        SqliteStore::review_restore(&auto, &options)?.stats(),
        restore.stats()
    );
    let full = root.join("manual");
    let dest = root.join("restored");
    fs::create_dir(&dest)?;
    assert!(
        store
            .full_backup_reviewed(&full, &backup, |_, _| {})
            .is_err()
    );
    assert!(SqliteStore::restore_reviewed(&auto, &dest, &options, &restore).is_err());
    assert!(!full.exists());
    assert_eq!(fs::read_dir(&dest)?.count(), 0);
    assert_eq!(
        store
            .full_backup_reviewed(&full, &changed, |_, _| {})?
            .missing,
        1
    );
    let reviewed = SqliteStore::review_restore(&auto, &options)?;
    let saved = SqliteStore::restore_reviewed(&auto, &dest, &options, &reviewed)?;
    let restored = SqliteStore::open_existing(saved.database)?;
    let files = restored.attachments(id)?;
    assert!(!files[0].missing && files[1].missing);
    Ok(())
}

#[test]
fn reviewed_output_requires_the_same_database_settings_and_archive() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let store = library(root)?;
    let dest = root.join("output");
    fs::remove_file(root.join("external.pdf"))?;
    let backup = store.review_backup()?;
    fs::write(root.join("library.toml"), b"version = 2")?;
    assert!(
        store
            .full_backup_reviewed(&dest, &backup, |_, _| {})
            .is_err()
    );
    assert!(!dest.exists());

    let auto = root.join("auto");
    let replacement = root.join("second");
    let options = reference_storage::RestoreOptions {
        allow_partial: true,
        ..Default::default()
    };
    store.automatic_backup(&auto)?;
    let review = SqliteStore::review_restore(&auto, &options)?;
    store.automatic_backup(&replacement)?;
    assert!(SqliteStore::restore_reviewed(&replacement, &dest, &options, &review).is_err());
    fs::rename(&auto, root.join("original"))?;
    fs::write(root.join("library.toml"), b"version = 3")?;
    store.automatic_backup(&auto)?;
    assert!(SqliteStore::restore_reviewed(&auto, &dest, &options, &review).is_err());
    assert!(!dest.exists());
    Ok(())
}

#[test]
fn reviewed_legacy_restore_stops_if_an_external_link_disappears() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut store = library(root)?;
    let legacy = root.join("legacy");
    store.backup_to(&legacy)?;
    let destination = root.join("restored");
    let options = reference_storage::RestoreOptions::default();
    let reviewed = SqliteStore::review_restore(&legacy, &options)?;
    fs::remove_file(root.join("external.pdf"))?;
    assert!(SqliteStore::restore_reviewed(&legacy, &destination, &options, &reviewed).is_err());
    assert!(!destination.exists());
    Ok(())
}

#[test]
fn legacy_restore_rejects_other_pdf_at_verified_external_path() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut store = library(root)?;
    let legacy = root.join("legacy");
    store.backup_to(&legacy)?;
    let destination = root.join("restored");
    let options = reference_storage::RestoreOptions::default();
    let reviewed = SqliteStore::review_restore(&legacy, &options)?;
    let external = root.join("external.pdf");
    fs::write(&external, FIRST)?;
    assert!(SqliteStore::restore_reviewed(&legacy, &destination, &options, &reviewed).is_err());
    assert!(SqliteStore::review_restore(&legacy, &options).is_err());
    assert!(SqliteStore::restore_from(&legacy, &destination).is_err());
    assert!(!destination.exists());
    assert_eq!(fs::read(&external)?, FIRST);
    fs::write(&external, LINK)?;
    let restored = SqliteStore::restore_reviewed(&legacy, &destination, &options, &reviewed)?;
    assert_eq!((restored.external, restored.missing), (1, 0));
    Ok(())
}

#[test]
fn legacy_restore_counts_managed_copies_including_trashed_papers() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut store = library(root)?;
    let [_, sample, _] = fixtures()?;
    let key = CitationKey::new(sample.id.clone()).ok_or("invalid key")?;
    let id = store
        .insert(&key, &sample.bibliography())?
        .ok_or("duplicate")?;
    store.attach(id, root.join("owned.pdf"), Role::Other, Mode::Managed)?;
    let legacy = root.join("legacy");
    store.backup_to(&legacy)?;
    let stats = SqliteStore::restore_preflight(&legacy, &Default::default())?;
    assert_eq!(stats.bytes, 2 * FIRST.len() as u64);
    assert_eq!((stats.works, stats.trashed), (2, 1));
    assert_eq!((stats.managed, stats.external, stats.missing), (2, 1, 0));
    assert_eq!(
        stats.database_bytes,
        fs::metadata(legacy.join("library.sqlite3"))?.len()
    );
    Ok(())
}

#[test]
fn legacy_restore_requires_a_pdf_even_if_the_stored_digest_matches() -> TestResult {
    use sha2::{Digest, Sha256};

    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut store = library(root)?;
    let legacy = root.join("legacy");
    let bytes = b"plain text";
    fs::write(root.join("external.pdf"), bytes)?;
    let hash: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    rusqlite::Connection::open(root.join("library.sqlite3"))?.execute(
        "UPDATE attachments SET sha256=?1 WHERE mode='external'",
        [hash],
    )?;
    store.backup_to(&legacy)?;
    assert!(SqliteStore::review_restore(&legacy, &Default::default()).is_err());
    let destination = root.join("restored");
    assert!(SqliteStore::restore_from(&legacy, &destination).is_err());
    assert!(!destination.exists());
    Ok(())
}

#[test]
fn restore_space_excludes_verified_links_but_includes_fallback_copies() -> TestResult {
    use reference_storage::RestoreOptions;
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let store = library(root)?;
    let both = (FIRST.len() + LINK.len()) as u64;
    let full = root.join("full");
    assert_eq!(store.review_backup()?.copy_bytes(), both);
    store.full_backup(&full, false, |_, _| {})?;
    let copies = SqliteStore::review_restore(&full, &RestoreOptions::default())?;
    assert_eq!(copies.copy_bytes(), both);
    let options = RestoreOptions {
        relink: true,
        ..Default::default()
    };
    let linked = SqliteStore::review_restore(&full, &options)?;
    assert_eq!(linked.stats().bytes, both);
    assert_eq!(linked.copy_bytes(), FIRST.len() as u64);
    fs::write(root.join("external.pdf"), FIRST)?;
    let target = root.join("new");
    assert!(SqliteStore::restore_reviewed(&full, &target, &options, &linked).is_err());
    assert!(!target.exists());
    let changed = SqliteStore::review_restore(&full, &options)?;
    assert_eq!(changed.copy_bytes(), both);
    Ok(())
}

#[test]
fn partial_recovery_preserves_expected_digests_until_manual_relink_or_removal() -> TestResult {
    use reference_storage::{AttachmentHealth, RestoreOptions};

    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut store = SqliteStore::open(root.join("library.sqlite3"))?;
    let [fixture, _, _] = fixtures()?;
    let id = store
        .insert(
            &CitationKey::new("paper").ok_or("key")?,
            &fixture.bibliography(),
        )?
        .ok_or("duplicate")?;
    let source = root.join("paper.pdf");
    fs::write(&source, FIRST)?;
    let linked = store.attach(id, &source, Role::Main, Mode::External)?;
    let copy = store.attach(id, &source, Role::Supplement, Mode::Managed)?;
    store.import_attachment(id, root, "missing.pdf", Role::Other)?;
    let auto = root.join("automatic");
    store.automatic_backup(&auto)?;
    let partial = RestoreOptions {
        allow_partial: true,
        ..Default::default()
    };
    let report = SqliteStore::restore_snapshot(&auto, &root.join("partial"), &partial)?;
    let mut library = SqliteStore::open_existing(&report.database)?;
    let files = library.attachments(id)?;
    assert_eq!(files[0].sha256, linked.sha256);
    assert_eq!(files[1].sha256, copy.sha256);
    assert_eq!(files[2].sha256, None);
    assert!(
        files
            .iter()
            .all(|file| file.missing && file.path.as_os_str().is_empty())
    );
    let audit = SqliteStore::audit_attachments(&report.database, Some(root))?;
    assert_eq!(audit.rows()[0].1, AttachmentHealth::Unavailable);
    assert_eq!(audit.rows()[2].1, AttachmentHealth::Unresolved);
    assert_eq!(audit.repairable(), 0);
    let reminder = SqliteStore::backup_reminder(&report.database)?;
    assert_eq!(reminder.missing, 3);
    assert_eq!(reminder.pdf_hashes, library.backup_preflight()?.pdf_hashes);
    assert_eq!(reminder.pdf_hashes.len(), 2);
    let next = root.join("second-automatic");
    library.automatic_backup(&next)?;
    let stats = SqliteStore::verify_backup(&next)?;
    assert_eq!(stats.pdf_hashes, reminder.pdf_hashes);
    assert!(stats.automatic && !next.join("attachments").exists());
    assert_eq!(
        SqliteStore::review_restore(&next, &partial)?.missing()[0].sha256,
        linked.sha256
    );

    // Relocation goes through the original database-only link policy.
    let archive = root.join("move");
    library.backup_to(&archive)?;
    let moved = SqliteStore::restore_from(&archive, root.join("moved"))?;
    let mut relocated = SqliteStore::open_existing(&moved.database)?;
    let moved_files = relocated.attachments(id)?;
    assert_eq!(moved_files.len(), files.len());
    for (old, current) in files.iter().zip(&moved_files) {
        assert_ne!(old.source, current.source);
        let mut expected = old.clone();
        expected.source = current.source.clone();
        assert_eq!(&expected, current);
    }
    assert!(relocated.review_relink(&files[0], &source).is_err());
    assert!(relocated.remove_attachment(&files[1]).is_err());
    assert_eq!(relocated.attachments(id)?, moved_files);
    let files = moved_files;
    fs::write(&source, LINK)?;
    assert!(relocated.relink_if_unchanged(&files[0], &source).is_err());
    let relink = relocated.review_relink(&files[0], &source)?;
    assert!(relink.requires_confirmation());
    assert!(!relink.preserves_copy());
    let changed = relocated.relink_reviewed(&relink)?;
    assert_ne!(changed.sha256, linked.sha256);
    assert_eq!(fs::read(changed.path)?, LINK);
    relocated.remove_attachment(&files[1])?;
    let db = rusqlite::Connection::open(moved.database)?;
    assert_eq!(
        db.query_row("SELECT count(*) FROM scrinium_missing_pdf", [], |r| r
            .get::<_, i64>(0))?,
        0
    );
    Ok(())
}

#[test]
fn refuses_an_unrecognized_recovery_table_instead_of_trusting_content() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let store = library(root)?;
    let path = root.join("library.sqlite3");
    rusqlite::Connection::open(&path)?.execute_batch(
        "CREATE TABLE scrinium_missing_pdf (attachment_id INTEGER, expected_sha256 TEXT)",
    )?;
    assert!(SqliteStore::open_existing(&path).is_err());
    assert!(store.automatic_backup(root.join("backup")).is_err());
    assert!(!root.join("backup").exists());
    Ok(())
}

#[test]
fn retention_is_bound_to_the_library_and_its_location_not_just_the_path() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let first = store.backup_preflight()?.library_id;
    drop(store);
    assert_eq!(
        SqliteStore::open_existing(&db)?
            .backup_preflight()?
            .library_id,
        first
    );
    let moved = dir.path().join("copy.db");
    fs::copy(&db, &moved)?;
    assert_ne!(
        SqliteStore::open_existing(&moved)?
            .backup_preflight()?
            .library_id,
        first
    );
    fs::rename(&db, dir.path().join("previous.db"))?;
    let new = SqliteStore::open(&db)?;
    assert_ne!(new.backup_preflight()?.library_id, first);
    Ok(())
}

#[test]
fn restoring_a_snapshot_and_reusing_the_original_path_starts_fresh_retention() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let original = SqliteStore::open(&db)?;
    let snapshot = dir.path().join("snapshot");
    original.automatic_backup(&snapshot)?;
    drop(original);
    let first = SqliteStore::verify_backup(&snapshot)?.library_id;
    let restored = SqliteStore::restore_from(&snapshot, dir.path().join("restored"))?;
    fs::rename(&db, dir.path().join("original.db"))?;
    fs::rename(restored.database, &db)?;
    let store = SqliteStore::open_existing(&db)?;
    assert_ne!(store.backup_preflight()?.library_id, first);
    assert_eq!(SqliteStore::verify_backup(&snapshot)?.library_id, first);
    Ok(())
}

#[test]
fn legacy_libraries_get_an_independent_retention_group_only_when_opened() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let store = library(dir.path())?;
    drop(store);
    rusqlite::Connection::open(&db)?.execute_batch("DROP TABLE scrinium_backup_lineage")?;
    let path_id = SqliteStore::backup_identity(&db)?;
    assert!(SqliteStore::retention_identity(&db).is_err());
    SqliteStore::backup_reminder(&db)?;
    assert!(SqliteStore::retention_identity(&db).is_err());
    let upgraded = SqliteStore::open_existing(&db)?;
    let id = SqliteStore::retention_identity(&db)?;
    assert_ne!(id, path_id);
    assert_eq!(upgraded.backup_preflight()?.library_id, id);
    assert_eq!(upgraded.backup_preflight()?.trashed, 1);
    drop(upgraded);
    let other = rusqlite::Connection::open(&db)?;
    other.execute_batch(
        "DROP TABLE scrinium_backup_lineage; CREATE TABLE scrinium_backup_lineage(x)",
    )?;
    assert!(SqliteStore::open_existing(&db).is_err());
    assert!(SqliteStore::retention_identity(&db).is_err());
    Ok(())
}

#[test]
fn external_rescue_does_not_trust_a_replacement_library_at_the_same_path() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let snapshot = dir.path().join("automatic");
    library(dir.path())?.automatic_backup(&snapshot)?;
    let options = reference_storage::RestoreOptions {
        library: Some(db.clone()),
        ..Default::default()
    };
    assert_eq!(
        SqliteStore::restore_preflight(&snapshot, &options)?.missing,
        0
    );
    fs::rename(&db, dir.path().join("previous.db"))?;
    library(dir.path())?;
    // The original managed directory is explicitly selected and can still
    // supply matching bytes. External paths from a different DB cannot.
    assert_eq!(
        SqliteStore::restore_preflight(&snapshot, &options)?.missing,
        1
    );
    Ok(())
}

#[test]
fn nested_snapshots_never_invalidate_parent_or_siblings() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let mut store = library(tmp.path())?;
    let full = tmp.path().join("full");
    let sibling = tmp.path().join("sibling");
    store.full_backup(&full, false, |_, _| {})?;
    store.full_backup(&sibling, false, |_, _| {})?;
    let parents = [full.clone(), full.join("attachments")];
    #[cfg(unix)]
    let parents = {
        let alias = tmp.path().join("alias");
        std::os::unix::fs::symlink(&full, &alias)?;
        parents.into_iter().chain([alias])
    };
    for parent in parents {
        let target = parent.join("nested");
        assert!(
            store
                .full_backup_reviewed(&target, &store.review_backup()?, |_, _| {})
                .is_err()
        );
        assert!(store.automatic_backup(&target).is_err());
        assert!(store.backup_to(&target).is_err());
        assert!(SqliteStore::restore_from(&sibling, &target).is_err());
        assert!(SqliteStore::export_backup_zip(&sibling, &target).is_err());
        assert!(!target.exists());
        assert_eq!(SqliteStore::verify_backup(&full)?.works, 1);
    }
    assert_eq!(
        SqliteStore::restore_from(&full, tmp.path().join("restored"))?.works,
        1
    );
    Ok(())
}

#[test]
fn nested_snapshot_is_refused_if_a_marker_appears_after_preflight() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let store = library(tmp.path())?;
    let target = tmp.path().join("nested");
    let marker = tmp.path().join("manifest.json");
    let result = store.full_backup(&target, false, |_, _| {
        let _ = fs::write(&marker, b"{}");
    });
    assert!(marker.exists());
    assert!(result.is_err());
    assert!(!target.exists());
    Ok(())
}

#[test]
fn interrupted_rotation_rechecks_remaining_bytes_and_rejects_foreign_files() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let store = library(tmp.path())?;
    let id = SqliteStore::retention_identity(&tmp.path().join("library.sqlite3"))?;
    let root = tmp.path().join(format!("Scrinium-{id}"));
    fs::create_dir(&root)?;
    let path = root.join("auto-123");
    store.automatic_backup(&path)?;
    let stats = SqliteStore::verify_backup(&path)?;
    let seal =
        SqliteStore::prepare_automatic_cleanup(&path, &id, stats.created, &stats.fingerprint)?;
    let resume = || SqliteStore::resume_automatic_cleanup(&root, &path, &id, &seal);
    fs::remove_file(path.join("README.html"))?;
    let foreign = path.join("unrelated.txt");
    fs::write(&foreign, "user data")?;
    assert!(resume().is_err());
    assert_eq!(fs::read_to_string(&foreign)?, "user data");
    fs::remove_file(foreign)?;
    let prefs = path.join("library.toml");
    fs::write(&prefs, "different data")?;
    assert!(resume().is_err());
    assert!(path.join("library.sqlite3").exists());
    fs::write(prefs, "version = 1")?;
    assert!(SqliteStore::resume_automatic_cleanup(&root, &path, &id, "wrong").is_err());
    resume()?;
    assert!(!path.exists());
    resume()?;
    assert_eq!(fs::read(tmp.path().join("external.pdf"))?, LINK);
    Ok(())
}

#[path = "../../../tests/fixtures/interruption.rs"]
mod interruption;

#[test]
fn process_exit_after_snapshot_requires_new_review_for_replaced_rescue_pdf() -> TestResult {
    if interruption::child() {
        let root = std::env::current_dir()?;
        let store = library(&root)?;
        store.automatic_backup(root.join("snapshot"))?;
        interruption::stop_at("snapshot");
        return Err("snapshot finished".into());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    interruption::interrupt(root, "snapshot")?;
    let db = root.join("library.sqlite3");
    let store = SqliteStore::open_existing(&db)?;
    let managed = store.attachments(ReferenceId(1))?.remove(0);
    let snapshot = root.join("snapshot");
    let target = root.join("restored");
    let options = reference_storage::RestoreOptions {
        library: Some(db),
        allow_partial: true,
        ..Default::default()
    };
    let review = SqliteStore::review_restore(&snapshot, &options)?;
    assert!(review.missing().is_empty());
    let replacement = b"%PDF-1.7\nother\n%%EOF";
    assert_eq!(replacement.len(), FIRST.len());
    fs::write(&managed.path, replacement)?;
    assert!(SqliteStore::restore_reviewed(&snapshot, &target, &options, &review).is_err());
    assert!(!target.exists());
    let changed = SqliteStore::review_restore(&snapshot, &options)?;
    assert_eq!(changed.missing().len(), 1);
    assert_eq!(changed.missing()[0].id, managed.id);
    let saved = SqliteStore::restore_reviewed(&snapshot, &target, &options, &changed)?;
    let restored = SqliteStore::open_existing(saved.database)?;
    let files = restored.attachments(ReferenceId(1))?;
    assert!(files[0].missing);
    assert_eq!(fs::read(&files[1].path)?, LINK);
    assert_eq!(fs::read(&managed.path)?, replacement);
    Ok(())
}
