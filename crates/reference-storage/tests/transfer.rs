use reference_application::Library;
use reference_import::Format;
use reference_storage::{
    SqliteStore,
    transfer::{self, Action, Status},
};
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const ITEMS: &str = "TY  - JOUR\nID  - A\nTI  - Study one\nDO  - 10.1000/AA\nPY  - 2024\nAU  - Smith, J\nER  -\nTY  - JOUR\nID  - B\nTI  - Study two\nPY  - 2024\nAU  - Smith, J\nER  -\n";

fn preview(db: &Path, file: &Path) -> TestResult<transfer::Preview> {
    Ok(transfer::preview(db, file, Format::Ris, "test", None)?)
}

#[test]
fn cancelled_import_resumes_without_duplicating_keys_or_losing_private_edits() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let file = tmp.path().join("input.ris");
    let mut library = Library::new(SqliteStore::open(&db)?);
    fs::write(&file, ITEMS)?;
    let before = fs::read(&db)?;
    let plan = preview(&db, &file)?;
    assert_eq!(before, fs::read(&db)?);
    assert!(plan.rows.iter().all(|r| r.status == Status::New));
    let cancel = AtomicBool::new(false);
    let first = transfer::apply(&db, &plan, &[Action::Insert; 2], &cancel, |n| {
        cancel.store(n == 1, Ordering::Relaxed)
    })?;
    assert_eq!((first.added, first.pending), (1, 1));
    let mut list = library.list()?;
    let row = list.remove(0);
    let mut edited = row.bibliography.clone();
    edited.title = "Local edits".into();
    library.edit(&row, &edited)?;
    let restart = preview(&db, &file)?;
    assert_eq!(restart.rows[0].status, Status::Existing);
    let second = transfer::apply(
        &db,
        &restart,
        &[Action::Keep, Action::Insert],
        &AtomicBool::new(false),
        |_| {},
    )?;
    assert_eq!((second.added, second.matched, second.pending), (1, 1, 0));
    assert_eq!(library.list()?[0].bibliography, edited);
    assert_eq!(library.list()?.len(), 2);
    let third = transfer::apply(
        &db,
        &preview(&db, &file)?,
        &[Action::Keep; 2],
        &AtomicBool::new(false),
        |_| {},
    )?;
    assert_eq!((third.matched, third.added), (2, 0));
    assert_eq!(transfer::history(&db)?.len(), 3);
    assert_eq!(fs::read_to_string(&file)?, ITEMS);
    Ok(())
}

#[test]
fn changed_source_requires_explicit_approval_and_rechecks_file_and_library() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("db");
    let file = tmp.path().join("input.ris");
    let mut library = Library::new(SqliteStore::open(&db)?);
    fs::write(&file, ITEMS)?;
    let plan = preview(&db, &file)?;
    let cancel = AtomicBool::new(false);
    fs::write(&file, ITEMS.replace("one", "new"))?;
    assert!(transfer::apply(&db, &plan, &[Action::Insert; 2], &cancel, |_| {}).is_err());
    assert!(library.list()?.is_empty());
    transfer::apply(
        &db,
        &preview(&db, &file)?,
        &[Action::Insert; 2],
        &cancel,
        |_| {},
    )?;
    fs::write(&file, ITEMS)?;
    let changed = preview(&db, &file)?;
    assert_eq!(changed.rows[0].status, Status::Changed);
    let row = &library.list()?[0];
    let mut edited = row.bibliography.clone();
    edited.year = Some(2025);
    library.edit(row, &edited)?;
    assert!(
        transfer::apply(
            &db,
            &changed,
            &[Action::Update, Action::Keep],
            &cancel,
            |_| {}
        )
        .is_err()
    );
    let update = transfer::apply(
        &db,
        &preview(&db, &file)?,
        &[Action::Update, Action::Keep],
        &cancel,
        |_| {},
    )?;
    assert_eq!((update.matched, update.updated, update.added), (2, 1, 0));
    assert_eq!(library.list()?[0].id, row.id);
    assert_eq!(library.list()?[0].citation_key, row.citation_key);
    assert_eq!(library.list()?[0].bibliography.title, "Study one");
    library.move_to_trash(&[row.id])?;
    assert_eq!(preview(&db, &file)?.rows[0].status, Status::Trashed);
    Ok(())
}

#[test]
fn missing_and_untrusted_pdfs_do_not_lose_valid_records_or_escape_the_root() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("db");
    let file = tmp.path().join("input.ris");
    let store = SqliteStore::open(&db)?;
    let root = tmp.path().join("PDF");
    fs::create_dir(&root)?;
    fs::write(tmp.path().join("secret.pdf"), b"%PDF-1.6\n")?;
    fs::write(root.join("main.pdf"), b"%PDF-1.6\n")?;
    fs::write(
        &file,
        "TY  - JOUR\nTI  - A\nL1  - internal-pdf://main.pdf\nL1  - supplement.pdf\nL1  - ../secret.pdf\nER  -\n",
    )?;
    let plan = transfer::preview(&db, &file, Format::Ris, "sample", Some(&root))?;
    assert_eq!(plan.rows[0].missing, 2);
    let result = transfer::apply(
        &db,
        &plan,
        &[Action::Insert],
        &AtomicBool::new(false),
        |_| {},
    )?;
    assert_eq!((result.attached, result.missing), (1, 2));
    let id = reference_application::ReferenceStore::list(&store)?[0].id;
    assert_eq!(store.attachments(id)?.len(), 2);
    fs::write(root.join("supplement.pdf"), b"%PDF-1.6\nsupp")?;
    let plan = transfer::preview(&db, &file, Format::Ris, "sample", Some(&root))?;
    let result = transfer::apply(&db, &plan, &[Action::Keep], &AtomicBool::new(false), |_| {})?;
    assert_eq!((result.added, result.attached, result.missing), (0, 2, 1));
    assert_eq!(store.attachments(id)?.len(), 2);
    Ok(())
}

#[test]
fn original_records_survive_edits_and_are_removed_on_permanent_deletion() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("db");
    let file = tmp.path().join("input.ris");
    let mut library = Library::new(SqliteStore::open(&db)?);
    fs::write(&file, ITEMS)?;
    let plan = preview(&db, &file)?;
    transfer::apply(
        &db,
        &plan,
        &[Action::Insert; 2],
        &AtomicBool::new(false),
        |_| {},
    )?;
    let first = library.list()?.remove(0);
    let mut work = first.bibliography.clone();
    work.title = "Private title".into();
    library.edit(&first, &work)?;
    assert_eq!(
        transfer::original(&db, first.id)?.as_ref(),
        Some(&plan.rows[0].record.raw)
    );
    library.move_to_trash(&[first.id])?;
    let conn = rusqlite::Connection::open(&db)?;
    let receipt = conn.query_row("SELECT id FROM trash", [], |r| r.get(0))?;
    library.delete_permanently(&[reference_application::TrashEntry {
        work_id: first.id,
        id: receipt,
    }])?;
    assert_eq!(
        conn.query_row(
            "SELECT count(*) FROM import_lines WHERE original IS NOT NULL",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        1
    );
    assert_eq!(preview(&db, &file)?.rows[0].status, Status::Trashed);
    Ok(())
}

#[test]
fn doi_collisions_and_repeated_source_ids_are_never_auto_inserted() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("db");
    let file = tmp.path().join("input.ris");
    let _store = SqliteStore::open(&db)?;
    fs::write(
        &file,
        ITEMS.replace(
            "TI  - Study two",
            "DO  - https://doi.org/10.1000/aa\nTI  - Study two",
        ),
    )?;
    let plan = preview(&db, &file)?;
    assert_eq!(plan.rows[1].status, Status::Ambiguous);
    let result = transfer::apply(
        &db,
        &plan,
        &[Action::Insert, Action::Skip],
        &AtomicBool::new(false),
        |_| {},
    )?;
    assert_eq!((result.added, result.review), (1, 1));
    fs::write(
        &file,
        ITEMS
            .replace("ID  - A", "ID  - DIFFERENT")
            .replace("Study one", "Revised study"),
    )?;
    assert_eq!(preview(&db, &file)?.rows[0].status, Status::Ambiguous);
    fs::write(&file, ITEMS.replace("ID  - B", "ID  - A"))?;
    assert_eq!(preview(&db, &file)?.rows[1].status, Status::Ambiguous);
    Ok(())
}
