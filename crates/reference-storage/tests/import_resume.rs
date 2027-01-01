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
    let preview = || {
        transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            "source",
            Some(root),
        )
    };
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
    let preview = || {
        transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            "source",
            Some(root),
        )
    };
    let cancel = AtomicBool::new(false);
    fs::write(root.join("a.pdf"), b"%PDF-1.7 A")?;
    let first = transfer::apply(&db, &preview()?, &[Action::Insert; 2], &cancel, |_| {})?;
    fs::remove_file(root.join("a.pdf"))?;
    fs::write(root.join("b.pdf"), b"%PDF-1.7 B")?;
    let no_root = transfer::preview(
        &db,
        &file,
        reference_import::parser(Format::Ris),
        "source",
        None,
    )?
    .resume(first.batch)?;
    assert!(!no_root.recheck_copy(0, 0));
    let paused = transfer::apply(&db, &no_root, &[Action::Keep], &cancel, |_| {})?;
    assert_eq!((paused.reused, paused.attached, paused.missing), (0, 0, 3));
    let retry = preview()?.resume(paused.batch)?;
    assert!(retry.recheck_copy(0, 0));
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
    let plan = transfer::preview(
        &db,
        &file,
        reference_import::parser(Format::Ris),
        "source",
        None,
    )?;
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

#[test]
fn changed_identity_holds_files_on_both_reimport_and_resume() -> TestResult {
    use reference_application::Library;
    for resume in [false, true] {
        for (edit, held) in [
            ("10.1000/bb", true),
            ("https://doi.org/10.1000/AA", false),
            ("10.1000/aa", false),
        ] {
            let dir = tempfile::tempdir()?;
            let root = dir.path();
            let db = root.join("library.sqlite3");
            let file = root.join("source.ris");
            fs::write(
                &file,
                "TY  - JOUR\nID  - A\nTI  - Original\nDO  - 10.1000/aa\nL1  - a.pdf\nER  -\n",
            )?;
            let mut library = Library::new(SqliteStore::open(&db)?);
            let preview = || {
                transfer::preview(
                    &db,
                    &file,
                    reference_import::parser(Format::Ris),
                    "test",
                    Some(root),
                )
            };
            let cancel = AtomicBool::new(false);
            let first = transfer::apply(&db, &preview()?, &[Action::Insert], &cancel, |_| {})?;
            let old = library.list()?.remove(0);
            let mut local = old.bibliography.clone();
            local.doi = Some(edit.to_owned());
            local.title = "Correction".into();
            library.edit(&old, &local)?;
            fs::write(root.join("a.pdf"), b"%PDF-1.5 recovered")?;
            let plan = if resume {
                preview()?.resume(first.batch)?
            } else {
                preview()?
            };
            let result = transfer::apply(&db, &plan, &[Action::Keep], &cancel, |_| {})?;
            assert_eq!(
                (result.attached, result.missing),
                (usize::from(!held), usize::from(held)),
                "{edit} resume={resume}"
            );
            assert_eq!(library.list()?[0].bibliography, local);
            let items = SqliteStore::open_existing(&db)?.attachments(old.id)?;
            assert_eq!(items.iter().all(|item| item.missing), held);
        }
    }
    Ok(())
}

#[test]
fn approval_covers_one_file_and_one_identity_only() -> TestResult {
    use reference_application::Library;
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library.sqlite3");
    let file = root.join("source.xml");
    fs::write(
        &file,
        "<record><ref-type>17</ref-type><title>Study</title><pmid>123</pmid><pdf-urls><url>a.pdf</url><url>b.pdf</url></pdf-urls></record>",
    )?;
    let mut library = Library::new(SqliteStore::open(&db)?);
    let preview = || {
        transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::EndNoteXml),
            "test",
            Some(root),
        )
    };
    let cancel = AtomicBool::new(false);
    let first = transfer::apply(&db, &preview()?, &[Action::Insert], &cancel, |_| {})?;
    assert_eq!(first.missing, 2);
    let old = library.list()?.remove(0);
    let mut local = old.bibliography.clone();
    local.pmid = Some("456".into());
    library.edit(&old, &local)?;
    fs::write(root.join("a.pdf"), b"%PDF-1.5 A")?;
    fs::write(root.join("b.pdf"), b"%PDF-1.5 B")?;
    let mut plan = preview()?.resume(first.batch)?;
    assert!(plan.requires_approval(0, 0) && plan.requires_approval(0, 1));
    plan.approve_attachment(0, 0, true)?;
    assert!(plan.approve_attachment(0, 2, true).is_err());
    fs::write(root.join("a.pdf"), b"%PDF-1.5 changed")?;
    let apply = |p: &transfer::Preview| transfer::apply(&db, p, &[Action::Keep], &cancel, |_| {});
    assert!(apply(&plan).is_err());
    fs::write(root.join("a.pdf"), b"%PDF-1.5 A")?;
    let first = apply(&plan)?;
    assert_eq!((first.attached, first.missing, first.held), (1, 1, 1));
    assert_eq!(transfer::history(&db)?[0], first);
    let mut plan = preview()?.resume(first.batch)?;
    assert!(!plan.requires_approval(0, 0));
    assert!(plan.requires_approval(0, 1));
    plan.approve_attachment(0, 1, true)?;
    let old = library.list()?.remove(0);
    local.title = "Another correction".into();
    library.edit(&old, &local)?;
    assert!(apply(&plan).is_err());
    let mut plan = preview()?.resume(first.batch)?;
    plan.approve_attachment(0, 1, true)?;
    let last = apply(&plan)?;
    assert_eq!((last.attached, last.missing, last.held), (2, 0, 0));
    assert!(preview()?.resume(last.batch).is_err());
    assert_eq!(
        SqliteStore::open_existing(&db)?.attachments(old.id)?.len(),
        2
    );
    Ok(())
}

#[test]
fn identical_history_without_identifiers_does_not_hold_an_attachment() -> TestResult {
    use reference_application::Library;
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library.sqlite3");
    let file = root.join("source.ris");
    fs::write(&file, "TY  - JOUR\nTI  - A\nL1  - a.pdf\nER  -\n")?;
    let mut library = Library::new(SqliteStore::open(&db)?);
    let preview = || {
        transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            "test",
            Some(root),
        )
    };
    let work = preview()?.rows.remove(0).record.work;
    library.register("example", &work)?;
    fs::write(root.join("a.pdf"), b"%PDF-1.5 A")?;
    let plan = preview()?;
    assert!(!plan.rows[0].identifier_conflict());
    assert!(!plan.requires_approval(0, 0));
    Ok(())
}
