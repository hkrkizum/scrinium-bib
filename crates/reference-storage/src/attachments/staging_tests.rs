//! Suspend a transfer at a known copy boundary. A separate connection with
//! no busy timeout must finish writing before the transfer may continue.
use super::paths::managed_dir;
use super::staging::copy_hook::on_copy;
use super::*;
use crate::transfer::{Action, apply, preview};
use reference_application::transfer::{Format, ImportedRecord, ParseError, Parser};
use reference_domain::ReferenceKind;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

// Exercise the copy boundary with a fixed decoder. Format adapters are tested separately.
fn fixture(format: Format, bytes: &[u8]) -> std::result::Result<Vec<ImportedRecord>, ParseError> {
    let mut row = ImportedRecord::new(
        std::str::from_utf8(bytes).map_err(|_| ParseError::InvalidEncoding)?,
        ReferenceKind::JournalArticle,
    );
    row.work.title = "Article".into();
    row.attachments = match format {
        Format::EndNoteXml => vec![
            "internal-pdf://one.pdf".into(),
            "internal-pdf://two.pdf".into(),
        ],
        Format::Ris => vec!["paper.pdf".into()],
        _ => return Err(ParseError::Malformed),
    };
    Ok(vec![row])
}

fn seeded(root: &Path) -> Result<(SqliteStore, Connection)> {
    let path = root.join("library");
    let store = SqliteStore::open(&path)?;
    store.db.execute(
        "INSERT INTO works(id,citation_key,kind,title,year,container_title,doi) VALUES(1,'sample','report','Study',NULL,NULL,NULL)",
        [],
    )?;
    let other = Connection::open(&path)?;
    other.busy_timeout(Duration::ZERO)?;
    fs::write(root.join("paper.pdf"), b"%PDF-1.7\ncontent")?;
    Ok((store, other))
}

#[test]
fn paused_copy_allows_tag_writes_and_survives_concurrent_library_open() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().to_owned();
    let (mut store, other) = seeded(&root)?;
    let work = ReferenceId(1);
    on_copy(move || {
        other.execute("INSERT INTO labels(kind,name) VALUES('tag','during')", [])?;
        let reader = SqliteStore::open_existing(root.join("library"))?;
        assert!(reader.attachments(work)?.is_empty());
        assert_eq!(fs::read_dir(root.join("library.files.pending"))?.count(), 1);
        Ok(())
    });
    let saved = store.import_attachment(work, dir.path(), "paper.pdf", AttachmentRole::Main)?;
    assert!(saved.path.is_file());
    assert!(
        store
            .db
            .prepare("SELECT 1 FROM labels WHERE name='during'")?
            .exists([])?
    );
    assert_eq!(fs::read_dir(staging_dir(&store.db)?)?.count(), 0);
    assert_eq!(store.attachments(work)?, [saved]);
    Ok(())
}

#[test]
fn trash_during_copy_prevents_publication_without_leaving_orphans() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut store, other) = seeded(dir.path())?;
    on_copy(move || {
        other.execute("INSERT INTO trash(work_id) VALUES(1)", [])?;
        Ok(())
    });
    let work = ReferenceId(1);
    let result = store.import_attachment(work, dir.path(), "paper.pdf", AttachmentRole::Main);
    assert!(matches!(result, Err(StorageError::Attachment)));
    assert!(store.db.prepare("SELECT 1 FROM trash")?.exists([])?);
    assert!(store.attachments(work)?.is_empty());
    assert_eq!(fs::read_dir(staging_dir(&store.db)?)?.count(), 0);
    assert_eq!(fs::read_dir(managed_dir(&store.db)?)?.count(), 0);
    Ok(())
}

#[test]
fn recovery_during_copy_does_not_override_another_editors_relink() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().to_owned();
    let (mut store, other) = seeded(&root)?;
    let work = ReferenceId(1);
    let previous = store.import_attachment(work, &root, "lost.pdf", AttachmentRole::Main)?;
    fs::write(root.join("lost.pdf"), b"%PDF-1.7 old")?;
    on_copy(move || {
        let mut second = SqliteStore::from_connection(other)?;
        second.relink_if_unchanged(&previous, root.join("paper.pdf"))?;
        Ok(())
    });
    let result = store.import_attachment(work, dir.path(), "lost.pdf", AttachmentRole::Main);
    assert!(matches!(result, Err(StorageError::Attachment)));
    let current = store.attachments(work)?;
    assert_eq!(current.len(), 1);
    assert_eq!(fs::read(&current[0].path)?, b"%PDF-1.7\ncontent");
    assert_eq!(fs::read_dir(staging_dir(&store.db)?)?.count(), 0);
    assert_eq!(fs::read_dir(managed_dir(&store.db)?)?.count(), 1);
    Ok(())
}

#[test]
fn cancellation_during_import_copy_can_resume_without_duplicates() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library");
    let store = SqliteStore::open(&db)?;
    let xml = root.join("rows.xml");
    fs::write(root.join("one.pdf"), b"%PDF-1.7 first")?;
    fs::write(root.join("two.pdf"), b"%PDF-1.7 second")?;
    fs::write(&xml, "two attachments")?;
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    on_copy(move || {
        flag.store(true, Ordering::Relaxed);
        Ok(())
    });
    let plan = || {
        preview(
            &db,
            &xml,
            Parser::new(Format::EndNoteXml, fixture),
            "source",
            Some(root),
        )
    };
    let stopped = apply(&db, &plan()?, &[Action::Insert], &cancel, |_| {})?;
    assert!(cancel.load(Ordering::Relaxed));
    assert_eq!(
        (stopped.added, stopped.attached, stopped.missing),
        (1, 0, 2)
    );
    assert_eq!(fs::read_dir(staging_dir(&store.db)?)?.count(), 0);
    assert_eq!(fs::read_dir(managed_dir(&store.db)?)?.count(), 0);
    assert!(store.attachments(ReferenceId(1))?.is_empty());
    cancel.store(false, Ordering::Relaxed);
    for _ in 0..2 {
        let resumed = apply(&db, &plan()?, &[Action::Keep], &cancel, |_| {})?;
        assert_eq!(
            (resumed.added, resumed.attached, resumed.missing),
            (0, 2, 0)
        );
        assert_eq!(store.attachments(ReferenceId(1))?.len(), 2);
        assert_eq!(fs::read_dir(managed_dir(&store.db)?)?.count(), 2);
    }
    Ok(())
}

#[test]
fn edits_to_an_existing_copy_during_relink_are_never_queued_for_removal() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut store, other) = seeded(dir.path())?;
    let work = ReferenceId(1);
    let source = dir.path().join("paper.pdf");
    let first = store.attach(work, &source, AttachmentRole::Main, AttachmentMode::Managed)?;
    fs::write(&source, b"%PDF-1.7 replacement")?;
    let target = first.path.clone();
    on_copy(move || {
        other.execute("INSERT INTO labels(kind,name) VALUES('tag','during')", [])?;
        fs::write(target, b"%PDF-1.7 changed during copy")?;
        Ok(())
    });
    let review = store.review_relink(&first, &source)?;
    assert!(store.relink_reviewed(&review).is_err());
    assert_eq!(fs::read(&first.path)?, b"%PDF-1.7 changed during copy");
    assert_eq!(store.attachments(work)?, [first]);
    assert_eq!(store.pending_attachment_cleanup()?, 0);
    Ok(())
}

#[test]
fn changed_lineage_during_import_staging_keeps_the_managed_directory_empty() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library");
    let store = SqliteStore::open(&db)?;
    let other = Connection::open(&db)?;
    let input = root.join("paper.ris");
    fs::write(&input, "one attachment")?;
    fs::write(root.join("paper.pdf"), b"%PDF-1.7 paper")?;
    let plan = preview(
        &db,
        &input,
        Parser::new(Format::Ris, fixture),
        "source",
        Some(root),
    )?;
    on_copy(move || {
        other.execute(
            "UPDATE scrinium_backup_lineage SET token=randomblob(16)",
            [],
        )?;
        Ok(())
    });
    let result = apply(
        &db,
        &plan,
        &[Action::Insert],
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(result.is_err_and(|e| e.is_stale_import()));
    assert!(store.attachments(ReferenceId(1))?.is_empty());
    assert_eq!(fs::read_dir(managed_dir(&store.db)?)?.count(), 0);
    assert_eq!(fs::read_dir(staging_dir(&store.db)?)?.count(), 0);
    Ok(())
}

/// The first digest authorizes retirement. A second, after commit, authorizes
/// unlink. Neither transaction may absorb the other or grow a third digest.
#[test]
fn managed_retirement_measures_two_writer_leases_and_a_concurrent_tag()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use reference_application::{TrashEntry, TrashStore};
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    use std::{sync::mpsc, time::Instant};

    let dir = tempfile::tempdir()?;
    let (mut store, other) = seeded(dir.path())?;
    let work = ReferenceId(1);
    let source = dir.path().join("paper.pdf");
    let mut sample = b"%PDF-1.7\n".to_vec();
    sample.resize(1024 * 1024, b'A');
    fs::write(&source, &sample)?;
    let managed = store.attach(work, &source, AttachmentRole::Main, AttachmentMode::Managed)?;
    store.move_to_trash(&[work])?;
    let id = other.query_row("SELECT id FROM trash", [], |r| r.get(0))?;

    let (start, wait) = mpsc::channel();
    let (observe, times) = mpsc::channel();
    let mut lease = None;
    store.db.trace_v2(
        TraceEventCodes::SQLITE_TRACE_PROFILE,
        Some(move |event: TraceEvent<'_>| {
            if let TraceEvent::Profile(statement, _) = event {
                match statement.sql().as_ref() {
                    "BEGIN IMMEDIATE" => {
                        lease = Some(Instant::now());
                        let _ = start.send(());
                    }
                    "COMMIT" => {
                        if let Some(begin) = lease.take() {
                            let _ = observe.send(begin.elapsed().as_micros());
                        }
                    }
                    _ => {}
                }
            }
        }),
    )?;
    other.busy_timeout(Duration::from_secs(10))?;
    let tag = std::thread::spawn(move || {
        wait.recv_timeout(Duration::from_secs(10)).ok()?;
        let begin = Instant::now();
        other
            .execute("INSERT INTO labels(kind,name) VALUES('tag','during')", [])
            .ok()?;
        Some(begin.elapsed().as_micros())
    });
    staging::HASHES.set(0);
    let cleanup = store.delete_permanently(&[TrashEntry { id, work_id: work }])?;
    let tag_us = tag
        .join()
        .map_err(|_| "tag thread stopped")?
        .ok_or("tag write failed")?;
    let leases: Vec<_> = times.try_iter().collect();
    let hashes = staging::HASHES.get();
    assert_eq!(cleanup, Cleanup::Complete);
    assert_eq!(hashes, 2);
    assert_eq!(leases.len(), 2);
    assert!(!managed.path.exists());
    assert_eq!(fs::read(source)?, sample);
    assert!(
        store
            .db
            .prepare("SELECT 1 FROM labels WHERE name='during'")?
            .exists([])?
    );
    println!(
        "\nPERF_PDF_RETIRE {{\"hashes\":{hashes},\"bytes\":{},\"writer_us\":{leases:?},\"tag_us\":{tag_us}}}",
        hashes * sample.len()
    );
    Ok(())
}

#[path = "../../../../tests/fixtures/interruption.rs"]
mod interruption;

fn two_file_plan(root: &Path) -> Result<crate::transfer::Preview> {
    preview(
        &root.join("library"),
        &root.join("input.xml"),
        Parser::new(Format::EndNoteXml, fixture),
        "source",
        Some(root),
    )
}

#[test]
fn process_exit_during_second_copy_preserves_first_receipt_and_releases_staging()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use crate::transfer::{PendingIndex, history};
    use reference_application::ReferenceStore;

    let cancel = AtomicBool::new(false);
    if interruption::child() {
        let root = std::env::current_dir()?;
        SqliteStore::open(root.join("library"))?;
        // Both files fit in a single chunk. The first commit precedes the
        // second callback; its sibling's staging lease is still held on exit.
        on_copy(|| {
            on_copy(|| {
                interruption::stop_at("second-copy");
                Ok(())
            });
            Ok(())
        });
        apply(
            &root.join("library"),
            &two_file_plan(&root)?,
            &[Action::Insert],
            &cancel,
            |_| {},
        )?;
        return Err("both copies finished".into());
    }

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library");
    fs::write(root.join("input.xml"), "two attachments")?;
    fs::write(root.join("one.pdf"), b"%PDF-1.7 first")?;
    fs::write(root.join("two.pdf"), b"%PDF-1.7 second")?;
    interruption::interrupt(root, "second-copy")?;
    assert_eq!(fs::read_dir(root.join("library.files.pending"))?.count(), 1);
    let store = SqliteStore::open_existing(&db)?;
    assert_eq!(fs::read_dir(staging_dir(&store.db)?)?.count(), 0);
    let work = store.list()?.remove(0);
    let saved = store.attachments(work.id)?;
    assert_eq!(saved.len(), 1);
    assert_eq!(fs::read(&saved[0].path)?, b"%PDF-1.7 first");
    let stopped = history(&db)?.remove(0);
    assert!(stopped.stopped);
    assert_eq!(
        (stopped.added, stopped.attached, stopped.missing),
        (1, 1, 1)
    );
    assert_eq!(
        PendingIndex::read(&db)?.batches().next(),
        Some(stopped.batch)
    );

    fs::remove_file(root.join("one.pdf"))?;
    let retry = two_file_plan(root)?.resume(stopped.batch)?;
    assert!(retry.recheck_copy(0, 0));
    fs::write(root.join("two.pdf"), b"%PDF-1.7 changed")?;
    let resume = |p| apply(&db, p, &[Action::Keep], &cancel, |_| {});
    assert!(matches!(
        resume(&retry),
        Err(StorageError::ImportAttachmentChanged { row: 0, slot: 1 })
    ));
    assert_eq!(store.attachments(work.id)?, saved);
    assert_eq!(history(&db)?, std::slice::from_ref(&stopped));
    let done = resume(&two_file_plan(root)?.resume(stopped.batch)?)?;
    assert_eq!((done.attached, done.missing, done.reused), (2, 0, 1));
    let files = store.attachments(work.id)?;
    assert_eq!(files.len(), 2);
    assert_eq!(files[0], saved[0]);
    assert_eq!(fs::read(&files[1].path)?, b"%PDF-1.7 changed");
    assert_eq!(fs::read_dir(managed_dir(&store.db)?)?.count(), 2);
    assert_eq!(store.list()?, [work]);
    assert!(two_file_plan(root)?.resume(done.batch).is_err());
    Ok(())
}

#[test]
fn failed_copy_receipt_rolls_back_the_attachment_and_its_file() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library");
    let store = SqliteStore::open(&db)?;
    let input = root.join("input.ris");
    fs::write(&input, "one attachment")?;
    fs::write(root.join("paper.pdf"), b"%PDF-1.7 paper")?;
    let plan = preview(
        &db,
        &input,
        Parser::new(Format::Ris, fixture),
        "source",
        Some(root),
    )?;
    store.db.execute_batch(
        "CREATE TRIGGER stop_copy BEFORE UPDATE OF attached ON import_lines
         WHEN NEW.attached>0 BEGIN SELECT RAISE(ABORT,'receipt failure'); END;",
    )?;
    assert!(
        apply(
            &db,
            &plan,
            &[Action::Insert],
            &AtomicBool::new(false),
            |_| {}
        )
        .is_err()
    );
    let stopped = crate::transfer::history(&db)?.remove(0);
    assert_eq!(
        (stopped.added, stopped.attached, stopped.missing),
        (1, 0, 1)
    );
    assert!(store.attachments(ReferenceId(1))?.is_empty());
    assert_eq!(fs::read_dir(managed_dir(&store.db)?)?.count(), 0);
    assert_eq!(fs::read_dir(staging_dir(&store.db)?)?.count(), 0);
    Ok(())
}

fn interrupt_keep(inherited: bool) -> std::result::Result<(), Box<dyn std::error::Error>> {
    use crate::transfer::history;

    let cancel = AtomicBool::new(false);
    if interruption::child() {
        let root = std::env::current_dir()?;
        let db = root.join("library");
        let mut plan = two_file_plan(&root)?;
        if inherited {
            plan = plan.resume(history(&db)?[0].batch)?;
        }
        assert_eq!(plan.recheck_copy(0, 0), inherited);
        // Only the second file needs copying. The first was rehashed.
        on_copy(|| {
            interruption::stop_at("after-verification");
            Ok(())
        });
        apply(&db, &plan, &[Action::Keep], &cancel, |_| {})?;
        return Err("both attachments finished".into());
    }

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library");
    let first = root.join("one.pdf");
    fs::write(root.join("input.xml"), "two attachments")?;
    fs::write(&first, b"%PDF-1.7 first")?;
    let store = SqliteStore::open(&db)?;
    let initial = apply(
        &db,
        &two_file_plan(root)?,
        &[Action::Insert],
        &cancel,
        |_| {},
    )?;
    assert_eq!((initial.attached, initial.missing), (1, 1));
    let saved = store.attachments(ReferenceId(1))?;
    drop(store);

    fs::write(root.join("two.pdf"), b"%PDF-1.7 second")?;
    if inherited {
        fs::remove_file(&first)?;
    }
    interruption::interrupt(root, "after-verification")?;
    if !inherited {
        fs::remove_file(&first)?;
    }
    let store = SqliteStore::open_existing(&db)?;
    assert_eq!(store.attachments(ReferenceId(1))?, saved);
    let stopped = history(&db)?.remove(0);
    assert!(stopped.stopped);
    assert_eq!(stopped.resumed_from, inherited.then_some(initial.batch));
    let retry = two_file_plan(root)?.resume(stopped.batch)?;
    let done = apply(&db, &retry, &[Action::Keep], &cancel, |_| {})?;
    assert_eq!((done.attached, done.missing, done.reused), (2, 0, 1));
    assert_eq!(
        (stopped.attached, stopped.missing, stopped.reused),
        (1, 1, usize::from(inherited))
    );
    let files = store.attachments(ReferenceId(1))?;
    assert_eq!(files.len(), 2);
    assert_eq!(files[0], saved[0]);
    assert_eq!(fs::read(&files[1].path)?, b"%PDF-1.7 second");
    assert_eq!(fs::read_dir(managed_dir(&store.db)?)?.count(), 2);
    Ok(())
}

#[test]
fn process_exit_after_keep_retains_verification_in_a_fresh_batch()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    interrupt_keep(false)
}

#[test]
fn process_exit_after_resume_counts_a_reverified_copy_without_its_source()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    interrupt_keep(true)
}

#[test]
fn matching_external_link_cannot_issue_a_managed_copy_receipt() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library");
    let store = SqliteStore::open(&db)?;
    let first = root.join("one.pdf");
    fs::write(root.join("input.xml"), "two attachments")?;
    fs::write(&first, b"%PDF-1.7 first")?;
    let import = |action| {
        apply(
            &db,
            &two_file_plan(root)?,
            &[action],
            &AtomicBool::new(false),
            |_| {},
        )
    };
    import(Action::Insert)?;
    // A link can have the same origin and bytes, but it is not a managed copy.
    store.db.execute(
        "UPDATE attachments SET mode='external',path=?1 WHERE origin='one.pdf'",
        [text(&first)?],
    )?;
    let kept = import(Action::Keep)?;
    assert_eq!((kept.attached, kept.missing, kept.reused), (0, 2, 0));
    fs::remove_file(&first)?;
    let retry = two_file_plan(root)?.resume(kept.batch)?;
    assert!(!retry.recheck_copy(0, 0));
    Ok(())
}
