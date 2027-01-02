mod support;

#[path = "attachments/audit.rs"]
mod audit;

use std::{fs, path::Path};

use reference_application::{ReferenceStore, TrashStore};
use reference_domain::{CitationKey, ReferenceId};
use reference_storage::{AttachmentMode as Mode, AttachmentRole as Role, SqliteStore};
use rusqlite::Connection;
use support::{TestResult, fixtures};

fn seeded(path: &Path) -> TestResult<(SqliteStore, ReferenceId)> {
    let mut store = SqliteStore::open(path)?;
    let [a, _, _] = fixtures()?;
    let key = CitationKey::new(a.id.clone()).ok_or("invalid key")?;
    let id = store.insert(&key, &a.bibliography())?.ok_or("key used")?;
    Ok((store, id))
}

const PDF: &[u8] = b"%PDF-1.5\nbody\n%%EOF\n";

#[test]
fn preview_never_creates_an_absent_library() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("absent.sqlite");
    let result = SqliteStore::preview_attachments(&path, ReferenceId(1));
    assert!(!path.exists());
    assert!(result.is_err());
    Ok(())
}

#[test]
fn preview_reads_only_committed_associations_while_a_writer_is_active() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("file.pdf");
    fs::write(&source, PDF)?;
    let main = store.attach(work, &source, Role::Main, Mode::Managed)?;
    let link = store.attach(work, &source, Role::Other, Mode::External)?;
    let missing = store.import_attachment(work, dir.path(), "unavailable.pdf", Role::Supplement)?;
    let writer = Connection::open(&path)?;
    writer.execute_batch("BEGIN IMMEDIATE; DELETE FROM attachments")?;
    let preview = SqliteStore::preview_attachments(&path, work)?;
    assert_eq!(preview, [main, link, missing]);
    assert!(SqliteStore::preview_attachments(&path, ReferenceId(work.0 + 1))?.is_empty());
    writer.execute_batch("ROLLBACK")?;
    assert_eq!(preview, store.attachments(work)?);
    Ok(())
}

#[test]
fn removal_checks_the_confirmed_version_and_only_deletes_managed_copies() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let path = root.join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = root.join("source.pdf");
    fs::write(&source, PDF)?;
    let first = store.attach(work, &source, Role::Main, Mode::Managed)?;
    let link = store.attach(work, &source, Role::Other, Mode::External)?;
    let pending = store.import_attachment(work, root, "missing.pdf", Role::Supplement)?;
    fs::remove_file(&first.path)?;
    let revised = SqliteStore::open(&path)?.relink_attachment(first.id, &source)?;
    assert!(store.remove_attachment(&first).is_err());
    assert!(revised.path.is_file());
    store.remove_attachment(&link)?;
    assert_eq!(fs::read(&source)?, PDF);
    assert!(store.remove_attachment(&link).is_err());
    store.remove_attachment(&pending)?;
    assert_eq!(store.attachments(work)?, std::slice::from_ref(&revised));
    store.remove_attachment(&revised)?;
    assert!(!revised.path.exists());
    assert_eq!(fs::read(source)?, PDF);
    assert!(SqliteStore::open(path)?.attachments(work)?.is_empty());
    Ok(())
}

#[test]
fn stale_relink_or_refresh_does_not_replace_another_editors_managed_pdf() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("one.pdf");
    fs::write(&source, PDF)?;
    let first = store.attach(work, &source, Role::Main, Mode::Managed)?;
    let mut other = SqliteStore::open_existing(&path)?;
    // Reconnecting a missing file creates a fresh managed path.
    fs::remove_file(&first.path)?;
    let missing = other.attachments(work)?.remove(0);
    let second = other.relink_if_unchanged(&missing, &source)?;
    assert_ne!(second.path, first.path);
    fs::write(&source, b"%PDF-1.6 replacement")?;
    assert!(store.relink_if_unchanged(&first, &source).is_err());
    fs::write(&second.path, b"%PDF-1.5 edited")?;
    assert!(store.refresh_if_unchanged(&first).is_err());
    assert_eq!(store.attachments(work)?, std::slice::from_ref(&second));
    let refreshed = other.refresh_if_unchanged(&second)?;
    assert_ne!(second.sha256, refreshed.sha256);
    assert!(store.relink_if_unchanged(&second, &source).is_err());
    assert!(store.refresh_if_unchanged(&second).is_err());
    assert_eq!(store.attachments(work)?, [refreshed]);
    assert_eq!(store.pending_attachment_cleanup()?, 0);
    assert_eq!(fs::read(second.path)?, b"%PDF-1.5 edited");
    assert_eq!(fs::read(source)?, b"%PDF-1.6 replacement");
    Ok(())
}

#[test]
fn rejected_removal_never_leaves_a_cleanup_job_or_deletes_a_trashed_copy() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("source.pdf");
    fs::write(&source, PDF)?;
    let main = store.attach(work, &source, Role::Main, Mode::Managed)?;
    let db = Connection::open(&path)?;
    db.execute_batch("CREATE TRIGGER stop BEFORE DELETE ON attachments BEGIN SELECT RAISE(ABORT, 'failed'); END;")?;
    assert!(store.remove_attachment(&main).is_err());
    assert!(!db.prepare("SELECT 1 FROM attachment_cleanup")?.exists([])?);
    db.execute_batch("DROP TRIGGER stop")?;
    store.move_to_trash(&[work])?;
    assert!(store.remove_attachment(&main).is_err());
    assert!(main.path.is_file());
    assert_eq!(SqliteStore::open(path)?.attachments(work)?, [main]);
    Ok(())
}

#[test]
fn same_names_distinct_copies_external_relink_and_purge() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let path = root.join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = root.join("file.pdf");
    fs::create_dir(root.join("more"))?;
    let extra = root.join("more/file.pdf");
    fs::write(&source, PDF)?;
    fs::write(&extra, b"%PDF-1.6\nappendix\n%%EOF\n")?;
    let main = store.attach(work, &source, Role::Main, Mode::Managed)?;
    assert!(store.relink_attachment(main.id, &main.path).is_err());
    assert!(main.path.is_file());
    let supplement = store.attach(work, &extra, Role::Supplement, Mode::Managed)?;
    let link = store.attach(work, &extra, Role::Other, Mode::External)?;
    assert_eq!(main.name, supplement.name);
    assert_ne!(main.path, supplement.path);
    assert_eq!(fs::read(&main.path)?, PDF);
    assert_eq!(fs::read(&supplement.path)?, fs::read(&extra)?);
    assert_ne!(main.sha256, supplement.sha256);
    let moved = root.join("moved.pdf");
    fs::rename(&extra, &moved)?;
    let mut store = SqliteStore::open(&path)?;
    let records = store.attachments(work)?;
    assert_eq!(records.len(), 3);
    assert!(records[2].missing);
    let updated = store.relink_attachment(link.id, &moved)?;
    assert_eq!(updated.path.canonicalize()?, moved.canonicalize()?);
    assert!(!updated.missing);
    store.move_to_trash(&[work])?;
    assert!(
        store
            .attach(work, &source, Role::Main, Mode::Managed)
            .is_err()
    );
    assert!(store.relink_attachment(link.id, &source).is_err());
    store.restore(&[store.trash_entry(work)?])?;
    assert_eq!(
        store.attachments(work)?,
        [main.clone(), supplement.clone(), updated]
    );
    store.move_to_trash(&[work])?;
    store.delete_permanently(&[store.trash_entry(work)?])?;
    assert!(store.attachments(work)?.is_empty());
    assert!(!main.path.exists() && !supplement.path.exists());
    assert!(source.is_file() && moved.is_file());
    Ok(())
}

#[test]
fn relative_import_remembers_missing_and_does_not_duplicate_on_retry() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (mut store, work) = seeded(&root.join("db.sqlite"))?;
    let first = store.import_attachment(work, root, "PDF/a.pdf", Role::Main)?;
    assert!(first.missing && first.sha256.is_none());
    assert_eq!(
        store.import_attachment(work, root, "PDF/a.pdf", Role::Main)?,
        first
    );
    fs::create_dir(root.join("PDF"))?;
    fs::write(root.join("PDF/a.pdf"), PDF)?;
    let next = store.import_attachment(work, root, r"PDF\a.pdf", Role::Main)?;
    assert!(!next.missing);
    assert_eq!(first.id, next.id);
    assert_eq!(
        store.import_attachment(work, root, "PDF/a.pdf", Role::Main)?,
        next
    );
    assert_eq!(store.attachments(work)?, [next]);
    let missing = store.import_attachment(work, root, "absent.pdf", Role::Supplement)?;
    let linked = store.relink_attachment(missing.id, root.join("PDF/a.pdf"))?;
    assert_eq!(missing.id, linked.id);
    assert!(!linked.missing);
    assert_eq!(linked.mode, Mode::Managed);
    Ok(())
}

#[test]
fn imported_paths_cannot_escape_or_follow_links_or_urls() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("PDF");
    fs::create_dir(&root)?;
    let (mut store, work) = seeded(&dir.path().join("db.sqlite"))?;
    fs::write(dir.path().join("secret.pdf"), PDF)?;
    for relative in [
        "../secret.pdf",
        r"..\secret.pdf",
        "/etc/foo.pdf",
        "file://server/x.pdf",
        "https://host/a.pdf",
        r"\\host\share\file.pdf",
        "C:/file.pdf",
        "foo:bar.pdf",
    ] {
        assert!(
            store
                .import_attachment(work, &root, relative, Role::Main)
                .is_err()
        );
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path(), root.join("outside"))?;
        assert!(
            store
                .import_attachment(work, &root, "outside/secret.pdf", Role::Main)
                .is_err()
        );
    }
    assert!(store.attachments(work)?.is_empty());
    Ok(())
}

#[test]
fn invalid_copy_and_failed_db_commit_do_not_publish_files() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let path = root.join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = root.join("file.pdf");
    fs::write(&source, b"not a PDF")?;
    assert!(
        store
            .attach(work, &source, Role::Main, Mode::Managed)
            .is_err()
    );
    fs::write(&source, PDF)?;
    let db = Connection::open(path)?;
    db.execute_batch("CREATE TRIGGER fail_insert BEFORE INSERT ON attachments BEGIN SELECT RAISE(ABORT, 'failed'); END;")?;
    assert!(
        store
            .attach(work, &source, Role::Main, Mode::Managed)
            .is_err()
    );
    assert!(store.attachments(work)?.is_empty());
    assert_eq!(fs::read_dir(root.join("db.sqlite.files"))?.count(), 0);
    assert_eq!(fs::read(&source)?, PDF);
    Ok(())
}

#[test]
fn recovery_distinguishes_incomplete_publication_from_committed_copy() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let path = root.join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = root.join("file.pdf");
    fs::write(&source, PDF)?;
    let main = store.attach(work, &source, Role::Main, Mode::Managed)?;
    drop(store);
    let pending = root.join("db.sqlite.files.pending");
    let interrupted = "pdf-abcdefghijklmnopqrstuvwx";
    let orphan = root
        .join("db.sqlite.files")
        .join(format!("{interrupted}.pdf"));
    fs::create_dir(pending.join(interrupted))?;
    fs::write(&orphan, PDF)?;
    fs::create_dir(pending.join(main.path.file_stem().ok_or("missing name")?))?;
    fs::write(pending.join("unrelated.txt"), b"kept")?;
    let store = SqliteStore::open(path)?;
    assert_eq!(store.attachments(work)?, [main]);
    assert!(!orphan.exists());
    assert_eq!(fs::read_dir(pending)?.count(), 1);
    Ok(())
}

#[test]
fn refresh_after_external_edit_checks_pdf_before_changing_hash() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("file.pdf");
    fs::write(&source, PDF)?;
    let main = store.attach(work, &source, Role::Main, Mode::Managed)?;
    fs::write(&main.path, b"invalid")?;
    assert!(store.refresh_attachment(main.id).is_err());
    assert_eq!(store.attachments(work)?[0].sha256, main.sha256);
    fs::write(&main.path, b"%PDF-1.5\nedited\n%%EOF\n")?;
    let revised = store.refresh_attachment(main.id)?;
    assert_ne!(revised.sha256, main.sha256);
    assert_eq!(revised.path, main.path);
    assert_eq!(fs::read(source)?, PDF);
    Ok(())
}

#[cfg(unix)]
#[test]
fn review041_pending_cleanup_does_not_block_the_next_library_open() -> TestResult {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("source.pdf");
    fs::write(&source, PDF)?;
    let copy = store.attach(work, &source, Role::Main, Mode::Managed)?;
    let parent = copy.path.parent().ok_or("managed directory")?;
    let prior = fs::metadata(parent)?.permissions();
    fs::set_permissions(parent, fs::Permissions::from_mode(0o555))?;
    // The association can be committed before file deletion reports an error.
    let removal = store.remove_attachment(&copy);
    drop(store);
    let pending = copy.path.exists();
    let reopened = SqliteStore::open_existing(&path);
    fs::set_permissions(parent, prior)?;
    assert!(pending, "run as an unprivileged user: {removal:?}");
    removal?;
    let reopened = reopened?;
    assert!(reopened.attachments(work)?.is_empty());
    assert_eq!(reopened.pending_attachment_cleanup()?, 1);
    assert_eq!(SqliteStore::read_pending_attachment_cleanup(&path)?, 1);
    let retry = SqliteStore::open_existing(&path)?;
    assert_eq!(retry.pending_attachment_cleanup()?, 0);
    assert!(!copy.path.exists());
    assert_eq!(fs::read(source)?, PDF);
    Ok(())
}

#[test]
fn cleanup_does_not_discard_unsafe_jobs_or_remove_active_files() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db.sqlite");
    assert!(SqliteStore::read_pending_attachment_cleanup(&path).is_err());
    assert!(!path.exists());
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("source.pdf");
    fs::write(&source, PDF)?;
    let copy = store.attach(work, &source, Role::Main, Mode::Managed)?;
    let db = Connection::open(&path)?;
    db.execute(
        "INSERT INTO attachment_cleanup SELECT path FROM attachments",
        [],
    )?;
    assert_eq!(
        SqliteStore::open_existing(&path)?.pending_attachment_cleanup()?,
        0
    );
    assert_eq!(fs::read(&copy.path)?, PDF);
    db.execute("INSERT INTO attachment_cleanup VALUES('../source.pdf')", [])?;
    assert!(SqliteStore::open_existing(&path).is_err());
    assert_eq!(store.pending_attachment_cleanup()?, 1);
    let token = "pdf-abcdefghijklmnopqrstuvwx.pdf";
    db.execute("UPDATE attachment_cleanup SET path=?1", [token])?;
    let obstacle = dir.path().join("db.sqlite.files").join(token);
    fs::create_dir(&obstacle)?;
    assert!(SqliteStore::open_existing(&path).is_err());
    assert!(obstacle.is_dir());
    #[cfg(unix)]
    {
        fs::remove_dir(&obstacle)?;
        std::os::unix::fs::symlink(&source, &obstacle)?;
        assert!(SqliteStore::open_existing(&path).is_err());
        assert!(obstacle.is_symlink());
    }
    assert_eq!(fs::read(source)?, PDF);
    Ok(())
}

#[cfg(windows)]
#[test]
fn file_open_without_delete_sharing_does_not_block_cleanup_of_another_copy() -> TestResult {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("source.pdf");
    fs::write(&source, PDF)?;
    let first = store.attach(work, &source, Role::Main, Mode::Managed)?;
    let second = store.attach(work, &source, Role::Other, Mode::Managed)?;
    let handle = fs::File::options()
        .read(true)
        .share_mode(1)
        .open(&first.path)?;
    store.remove_attachment(&first)?;
    store.remove_attachment(&second)?;
    assert!(first.path.exists() && !second.path.exists());
    assert_eq!(
        SqliteStore::open_existing(&path)?.pending_attachment_cleanup()?,
        1
    );
    drop(handle);
    assert_eq!(
        SqliteStore::open_existing(&path)?.pending_attachment_cleanup()?,
        0
    );
    assert!(!first.path.exists());
    assert_eq!(fs::read(source)?, PDF);
    Ok(())
}

#[test]
fn managed_relink_never_silently_loses_edited_or_different_content() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("source.pdf");
    fs::write(&source, PDF)?;
    let managed = store.attach(work, &source, Role::Main, Mode::Managed)?;
    let edits = b"%PDF-1.7 annotated in external editor";
    fs::write(&managed.path, edits)?;
    assert!(store.relink_if_unchanged(&managed, &source).is_err());
    assert_eq!(fs::read(&managed.path)?, edits);
    assert_eq!(store.attachments(work)?, std::slice::from_ref(&managed));
    let updated = store.refresh_if_unchanged(&managed)?;
    assert!(store.relink_if_unchanged(&updated, &source).is_err());
    drop(store);
    let reopened = SqliteStore::open_existing(&path)?;
    assert_eq!(reopened.attachments(work)?, [updated]);
    assert_eq!(reopened.pending_attachment_cleanup()?, 0);
    assert_eq!(fs::read(&managed.path)?, edits);
    assert_eq!(fs::read(&source)?, PDF);
    Ok(())
}

#[test]
fn reviewed_replacement_keeps_the_exact_edited_copy_and_can_export_without_overwriting()
-> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("source.pdf");
    fs::write(&source, PDF)?;
    let managed = store.attach(work, &source, Role::Main, Mode::Managed)?;
    assert_eq!(store.relink_if_unchanged(&managed, &source)?, managed);
    let edits = b"%PDF-1.7 with notes";
    fs::write(&managed.path, edits)?;
    let review = store.review_relink(&managed, &source)?;
    assert!(review.requires_confirmation());
    assert!(review.preserves_copy());
    let target = dir.path().join("edits.pdf");
    assert!(store.save_previous_pdf(&review, &source).is_err());
    store.save_previous_pdf(&review, &target)?;
    assert_eq!(fs::read(&target)?, edits);
    assert_eq!(fs::read(&source)?, PDF);
    assert_eq!(store.attachments(work)?, std::slice::from_ref(&managed));
    let replacement = store.relink_reviewed(&review)?;
    assert_eq!(replacement.id, managed.id);
    assert_eq!(fs::read(&replacement.path)?, PDF);
    assert!(store.relink_reviewed(&review).is_err());
    drop(store);
    let store = SqliteStore::open_existing(&path)?;
    let files = store.attachments(work)?;
    assert_eq!(files.len(), 2);
    assert_eq!(files[0], replacement);
    assert_eq!(files[1].path, managed.path);
    assert_eq!(files[1].role, Role::Other);
    assert_ne!(files[1].name, managed.name);
    assert_ne!(files[1].sha256, files[0].sha256);
    assert_eq!(fs::read(&files[1].path)?, edits);
    assert_eq!(store.pending_attachment_cleanup()?, 0);
    let snapshot = dir.path().join("backup");
    store.full_backup(&snapshot, false, |_, _| {})?;
    assert_eq!(SqliteStore::verify_backup(&snapshot)?.managed, 2);
    Ok(())
}

#[test]
fn reviewed_replacement_refuses_changed_bytes_and_rolls_back_a_failed_publication() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("source.pdf");
    fs::write(&source, PDF)?;
    let first = store.attach(work, &source, Role::Main, Mode::Managed)?;
    fs::write(&source, b"%PDF-1.7 replacement")?;
    let review = store.review_relink(&first, &source)?;
    fs::write(&source, b"%PDF-1.7 unexpected!")?;
    assert!(store.relink_reviewed(&review).is_err());
    let review = store.review_relink(&first, &source)?;
    fs::write(&first.path, b"%PDF-1.7 edit")?;
    assert!(store.relink_reviewed(&review).is_err());
    assert!(
        store
            .save_previous_pdf(&review, &dir.path().join("unsafe.pdf"))
            .is_err()
    );
    assert!(!dir.path().join("unsafe.pdf").exists());
    let review = store.review_relink(&first, &source)?;
    let other = Connection::open(&path)?;
    other.execute_batch("CREATE TRIGGER stop BEFORE INSERT ON attachments BEGIN SELECT RAISE(ABORT, 'failed'); END;")?;
    assert!(store.relink_reviewed(&review).is_err());
    assert_eq!(fs::read(&first.path)?, b"%PDF-1.7 edit");
    assert_eq!(
        fs::read_dir(first.path.parent().ok_or("managed path")?)?.count(),
        1
    );
    assert_eq!(store.attachments(work)?, [first]);
    assert_eq!(store.pending_attachment_cleanup()?, 0);
    Ok(())
}

#[cfg(unix)]
#[test]
fn relink_refuses_redirected_managed_path_even_when_it_looks_missing() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let (mut store, work) = seeded(&db)?;
    let source = dir.path().join("original.pdf");
    fs::write(&source, PDF)?;
    let old = store.attach(work, &source, Role::Main, Mode::Managed)?;
    fs::remove_file(&old.path)?;
    let displayed = store.attachments(work)?.remove(0);
    let review = store.review_relink(&displayed, &source)?;
    std::os::unix::fs::symlink(&source, &old.path)?;
    assert!(store.review_relink(&displayed, &source).is_err());
    assert!(store.relink_reviewed(&review).is_err());
    assert_eq!(store.attachments(work)?, [displayed]);
    assert!(old.path.is_symlink());
    assert_eq!(fs::read(&source)?, PDF);
    Ok(())
}

#[test]
fn edited_copy_blocks_detach_and_permanent_deletion_even_if_length_matches() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("source.pdf");
    fs::write(&source, PDF)?;
    let copy = store.attach(work, &source, Role::Main, Mode::Managed)?;
    let edited = b"%PDF-1.5\nedit\n%%EOF\n";
    assert_eq!(edited.len(), PDF.len());
    fs::write(&copy.path, edited)?;
    assert!(store.remove_attachment(&copy).is_err());
    store.move_to_trash(&[work])?;
    let receipt = store.trash_entry(work)?;
    assert!(store.delete_permanently(&[receipt]).is_err());
    store.restore(&[receipt])?;
    assert_eq!(store.pending_attachment_cleanup()?, 0);
    assert_eq!(fs::read(&copy.path)?, edited);
    assert_eq!(store.attachments(work)?, std::slice::from_ref(&copy));
    let renewed = store.refresh_if_unchanged(&copy)?;
    store.remove_attachment(&renewed)?;
    assert!(!copy.path.exists());
    Ok(())
}

#[test]
fn legacy_job_without_a_recorded_digest_does_not_authorize_deletion() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("source.pdf");
    fs::write(&source, PDF)?;
    let copy = store.attach(work, &source, Role::Main, Mode::Managed)?;
    let db = Connection::open(&path)?;
    db.execute_batch(
        "INSERT INTO attachment_cleanup SELECT path FROM attachments; DELETE FROM attachments",
    )?;
    let reopened = SqliteStore::open_existing(&path)?;
    assert_eq!(reopened.pending_attachment_cleanup()?, 1);
    assert_eq!(fs::read(copy.path)?, PDF);
    Ok(())
}

#[cfg(unix)]
#[test]
fn retry_after_restart_preserves_edited_copy_until_original_returns() -> TestResult {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("source.pdf");
    fs::write(&source, PDF)?;
    let copy = store.attach(work, &source, Role::Main, Mode::Managed)?;
    let parent = copy.path.parent().ok_or("missing parent")?;
    let prior = fs::metadata(parent)?.permissions();
    fs::set_permissions(parent, fs::Permissions::from_mode(0o555))?;
    let removal = store.remove_attachment(&copy);
    fs::set_permissions(parent, prior)?;
    removal?;
    assert_eq!(store.pending_attachment_cleanup()?, 1);
    fs::write(&copy.path, b"edited")?;
    let reopened = SqliteStore::open_existing(&path)?;
    assert_eq!(reopened.pending_attachment_cleanup()?, 1);
    assert_eq!(fs::read(&copy.path)?, b"edited");
    fs::write(&copy.path, PDF)?;
    assert_eq!(
        SqliteStore::open_existing(&path)?.pending_attachment_cleanup()?,
        0
    );
    assert!(!copy.path.exists());
    Ok(())
}

#[test]
fn rescue_truncated_managed_pdf_keeps_exact_previous_bytes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("source.pdf");
    fs::write(&source, PDF)?;
    let copy = store.attach(work, &source, Role::Main, Mode::Managed)?;
    for damage in [&b""[..], b"broken"] {
        fs::write(&copy.path, damage)?;
        let plan = store.review_relink(&copy, &source)?;
        assert!(plan.requires_confirmation());
        assert!(plan.damaged());
        assert!(plan.preserves_copy());
        let target = dir.path().join(format!("rescued-{}.pdf", damage.len()));
        store.save_previous_pdf(&plan, &target)?;
        assert_eq!(fs::read(&target)?, damage);
        assert_eq!(store.attachments(work)?, std::slice::from_ref(&copy));
        fs::write(&copy.path, b"late edit")?;
        assert!(store.relink_reviewed(&plan).is_err());
        assert_eq!(fs::read(&copy.path)?, b"late edit");
    }
    fs::write(&copy.path, b"")?;
    let plan = store.review_relink(&copy, &source)?;
    let replacement = store.relink_reviewed(&plan)?;
    assert_eq!(fs::read(&replacement.path)?, PDF);
    let files = SqliteStore::open_existing(&path)?.attachments(work)?;
    assert_eq!(files.len(), 2);
    assert_eq!(files[1].path, copy.path);
    assert!(files[1].name.starts_with("damaged-"));
    assert!(fs::read(&files[1].path)?.is_empty());
    let snapshot = dir.path().join("backup");
    store.full_backup(&snapshot, false, |_, _| {})?;
    let restored = SqliteStore::restore_from(&snapshot, dir.path().join("restored"))?;
    let restored = SqliteStore::open_existing(&restored.database)?.attachments(work)?;
    assert_eq!(fs::read(&restored[0].path)?, PDF);
    assert!(fs::read(&restored[1].path)?.is_empty());
    assert_eq!(files[1].role, Role::Other);
    assert_eq!(store.pending_attachment_cleanup()?, 0);
    Ok(())
}

#[test]
fn cleanup_after_commit_keeps_failed_jobs_and_retries() -> TestResult {
    use reference_application::Cleanup;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("source.pdf");
    fs::write(&source, PDF)?;
    let managed = store.attach(work, &source, Role::Main, Mode::Managed)?;
    let link = store.attach(work, &source, Role::Other, Mode::External)?;
    let name = managed
        .path
        .file_name()
        .ok_or("path")?
        .to_str()
        .ok_or("utf8")?;
    assert_eq!(store.remove_attachment(&managed)?, Cleanup::Complete);
    fs::create_dir(&managed.path)?;
    let con = Connection::open(&path)?;
    con.execute("INSERT INTO attachment_cleanup(path) VALUES(?1)", [name])?;
    assert_eq!(store.remove_attachment(&link)?, Cleanup::Pending);
    assert!(store.attachments(work)?.is_empty());
    store.move_to_trash(&[work])?;
    assert_eq!(
        store.delete_permanently(&[store.trash_entry(work)?])?,
        Cleanup::Pending
    );
    assert!(!con.prepare("SELECT 1 FROM works")?.exists([])?);
    assert_eq!(store.pending_attachment_cleanup()?, 1);
    assert!(managed.path.is_dir());
    fs::remove_dir(&managed.path)?;
    assert_eq!(
        SqliteStore::open_existing(path)?.pending_attachment_cleanup()?,
        0
    );
    assert_eq!(fs::read(source)?, PDF);
    Ok(())
}

#[test]
fn an_attachment_selection_and_relink_cannot_cross_copied_libraries() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let second = dir.path().join("copy.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("main.pdf");
    let replacement = dir.path().join("new.pdf");
    fs::write(&source, PDF)?;
    fs::write(&replacement, b"%PDF-1.7 changed")?;
    let item = store.attach(work, &source, Role::Main, Mode::External)?;
    let review = store.review_relink(&item, &replacement)?;
    assert!(review.requires_confirmation());
    drop(store);
    fs::copy(&path, &second)?;
    fs::rename(&path, dir.path().join("old.sqlite"))?;
    fs::copy(&second, &path)?;
    for db in [&second, &path] {
        let mut other = SqliteStore::open_existing(db)?;
        assert!(other.relink_reviewed(&review).is_err());
        assert!(other.review_relink(&item, &replacement).is_err());
        assert!(other.refresh_if_unchanged(&item).is_err());
        assert!(other.remove_attachment(&item).is_err());
        assert_eq!(other.attachments(work)?[0].path, source);
        assert_eq!(other.pending_attachment_cleanup()?, 0);
    }
    Ok(())
}

#[test]
fn failed_attachment_readback_rolls_back_before_publishing_managed_bytes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("main.pdf");
    fs::write(&source, PDF)?;
    Connection::open(&path)?.execute_batch(
        "CREATE TRIGGER lose_new_row AFTER INSERT ON attachments BEGIN
            DELETE FROM attachments WHERE id=NEW.id; END;",
    )?;
    assert!(
        store
            .attach(work, &source, Role::Main, Mode::Managed)
            .is_err()
    );
    let managed = dir.path().join("library.sqlite.files");
    assert!(!managed.exists() || fs::read_dir(managed)?.next().is_none());
    assert!(store.attachments(work)?.is_empty());
    assert_eq!(store.pending_attachment_cleanup()?, 0);
    Ok(())
}

#[test]
fn saving_previous_pdf_requires_the_same_active_library_and_work() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let (mut store, work) = seeded(&path)?;
    let source = dir.path().join("main.pdf");
    let target = dir.path().join("saved.pdf");
    fs::write(&source, PDF)?;
    let item = store.attach(work, &source, Role::Main, Mode::Managed)?;
    fs::write(&source, b"%PDF-1.7 changed")?;
    let review = store.review_relink(&item, &source)?;
    assert!(review.preserves_copy());
    drop(store);
    fs::rename(&path, dir.path().join("old.sqlite"))?;
    fs::copy(dir.path().join("old.sqlite"), &path)?;
    let mut other = SqliteStore::open_existing(&path)?;
    assert!(other.save_previous_pdf(&review, &target).is_err());
    let current = other.attachments(work)?.remove(0);
    let fresh = other.review_relink(&current, &source)?;
    other.move_to_trash(&[work])?;
    assert!(other.save_previous_pdf(&fresh, &target).is_err());
    assert!(!target.exists());
    Ok(())
}
