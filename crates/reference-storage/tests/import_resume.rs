//! A completed PDF may be reused only within its own unfinished transfer.
use reference_domain::ReferenceId;
use reference_import::Format;
use reference_storage::{
    SqliteStore,
    transfer::{self, Action},
};
use std::{fs, sync::atomic::AtomicBool};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Retry {
    Verified,
    Legacy,
    ChangedCopy,
    ChangedSource,
    OrdinaryKeep,
}

fn retry(mode: Retry) -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library.sqlite3");
    let file = root.join("source.ris");
    let first = root.join("a.pdf");
    fs::write(
        &file,
        "TY  - JOUR\nTI  - Article\nL1  - a.pdf\nL1  - b.pdf\nER  -\n",
    )?;
    fs::write(&first, b"%PDF-1.7 A")?;
    let cancel = AtomicBool::new(false);
    let preview = || transfer::preview(&db, &file, Format::Ris, "source", Some(root));
    let store = SqliteStore::open(&db)?;
    let initial = transfer::apply(&db, &preview()?, &[Action::Insert], &cancel, |_| {})?;
    assert_eq!((initial.attached, initial.missing), (1, 1));
    let work = ReferenceId(1);
    let saved = store.attachments(work)?.remove(0);
    drop(store);
    fs::rename(&first, root.join("outside.pdf"))?;
    fs::write(root.join("b.pdf"), b"%PDF-1.7 B")?;
    match mode {
        Retry::ChangedCopy => fs::write(&saved.path, b"%PDF-1.7 C")?,
        Retry::ChangedSource => fs::write(&first, b"%PDF-1.7 D")?,
        Retry::Legacy => rusqlite::Connection::open(&db)?
            .execute_batch("DROP TABLE IF EXISTS scrinium_import_copies")?,
        _ => {}
    }
    let store = SqliteStore::open_existing(&db)?;
    let plan = if mode == Retry::OrdinaryKeep {
        preview()?
    } else {
        preview()?.resume(initial.batch)?
    };
    assert_eq!(
        plan.recheck_copy(0, 0),
        matches!(mode, Retry::Verified | Retry::ChangedCopy)
    );
    let result = transfer::apply(&db, &plan, &[Action::Keep], &cancel, |_| {})?;
    assert_eq!(result.reused, usize::from(mode == Retry::Verified));
    if mode == Retry::Verified {
        assert_eq!(
            (result.attached, result.missing, result.mismatched),
            (2, 0, 0)
        );
        assert!(preview()?.resume(result.batch).is_err());
    } else {
        let mismatched = usize::from(matches!(mode, Retry::ChangedCopy | Retry::ChangedSource));
        assert_eq!(
            (result.attached, result.missing, result.mismatched),
            (1, 1, mismatched)
        );
    }
    let files = store.attachments(work)?;
    assert_eq!(files.len(), 2);
    assert_eq!(files[0], saved);
    assert_eq!(fs::read(&files[1].path)?, b"%PDF-1.7 B");
    assert_eq!(transfer::history(&db)?[0], result);
    Ok(())
}

#[test]
fn verified_managed_pdf_survives_a_retry_when_its_source_has_moved() -> TestResult {
    retry(Retry::Verified)
}

#[test]
fn missing_source_does_not_authorize_unverified_or_edited_files() -> TestResult {
    for mode in [
        Retry::Legacy,
        Retry::OrdinaryKeep,
        Retry::ChangedCopy,
        Retry::ChangedSource,
    ] {
        retry(mode)?;
    }
    Ok(())
}

#[test]
fn previous_copy_proof_tracks_original_positions_across_multiple_retries() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library.sqlite3");
    let file = root.join("source.ris");
    let store = SqliteStore::open(&db)?;
    fs::write(
        &file,
        "TY  - JOUR\nTI  - Done\nER  -\nTY  - JOUR\nTI  - Partial\nL1  - a.pdf\nL1  - b.pdf\nL1  - c.pdf\nER  -\n",
    )?;
    let preview = || transfer::preview(&db, &file, Format::Ris, "source", Some(root));
    let cancel = AtomicBool::new(false);
    fs::write(root.join("a.pdf"), b"%PDF-1.7 A")?;
    let first = transfer::apply(&db, &preview()?, &[Action::Insert; 2], &cancel, |_| {})?;
    fs::remove_file(root.join("a.pdf"))?;
    fs::write(root.join("b.pdf"), b"%PDF-1.7 B")?;
    let no_root =
        transfer::preview(&db, &file, Format::Ris, "source", None)?.resume(first.batch)?;
    assert!(!no_root.recheck_copy(0, 0));
    let retry = preview()?.resume(first.batch)?;
    let next = transfer::apply(&db, &retry, &[Action::Keep], &cancel, |_| {})?;
    assert_eq!((next.attached, next.reused, next.missing), (2, 1, 1));
    fs::remove_file(root.join("b.pdf"))?;
    fs::write(root.join("c.pdf"), b"%PDF-1.7 C")?;
    let retry = preview()?.resume(next.batch)?;
    assert!(retry.recheck_copy(0, 0) && retry.recheck_copy(0, 1));
    let done = transfer::apply(&db, &retry, &[Action::Keep], &cancel, |_| {})?;
    assert_eq!((done.attached, done.reused, done.missing), (3, 2, 0));
    assert_eq!(store.attachments(ReferenceId(2))?.len(), 3);
    let backup = root.join("full");
    store.full_backup(&backup, false, |_, _| {})?;
    let restored = SqliteStore::restore_from(&backup, root.join("restored"))?;
    assert_eq!(transfer::history(&restored.database)?[0], done);
    Ok(())
}

#[test]
fn unrecognized_partial_receipt_table_stops_before_the_first_write() -> TestResult {
    use reference_application::ReferenceStore;
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let file = dir.path().join("input.ris");
    fs::write(&file, "TY  - JOUR\nTI  - Study\nER  -\n")?;
    let plan = transfer::preview(&db, &file, Format::Ris, "source", None)?;
    let other = rusqlite::Connection::open(&db)?;
    other.execute("CREATE TABLE scrinium_import_copies(fake)", [])?;
    assert!(
        transfer::apply(
            &db,
            &plan,
            &[Action::Insert],
            &AtomicBool::new(false),
            |_| {}
        )
        .is_err()
    );
    assert!(store.list()?.is_empty());
    assert!(!other.prepare("SELECT 1 FROM import_runs")?.exists([])?);
    Ok(())
}
