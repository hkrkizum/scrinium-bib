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
