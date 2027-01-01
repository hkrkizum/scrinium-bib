use reference_application::Library;
use reference_domain::LabelKind;
use reference_import::Format;
use reference_storage::{
    SqliteStore, StorageError,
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
    Ok(transfer::preview(
        db,
        file,
        reference_import::parser(Format::Ris),
        "test",
        None,
    )?)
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
    let hint = "\u{5c71}\u{7530} 2026";
    library.edit_labeled(&row, &edited, hint)?;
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
    let saved = library.list()?.remove(0);
    assert_eq!(saved.citation_key.label(), hint);
    assert_eq!(saved.citation_key.public_id(), row.citation_key.public_id());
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
    let plan = transfer::preview(
        &db,
        &file,
        reference_import::parser(Format::Ris),
        "sample",
        Some(&root),
    )?;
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
    let plan = transfer::preview(
        &db,
        &file,
        reference_import::parser(Format::Ris),
        "sample",
        Some(&root),
    )?;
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

#[test]
fn endnote_import_accepts_tag_and_collection_writes_between_durable_rows() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let file = tmp.path().join("input.xml");
    let mut classifier = Library::new(SqliteStore::open(&db)?);
    let rows = (1..=150)
        .map(|n| format!("<record><ref-type>17</ref-type><title>Study {n}</title><rec-number>{n}</rec-number></record>"))
        .collect::<String>();
    fs::write(&file, format!("<records>{rows}</records>"))?;
    let plan = transfer::preview(
        &db,
        &file,
        reference_import::parser(Format::EndNoteXml),
        "test",
        None,
    )?;
    let (ready, committed) = std::sync::mpsc::channel();
    let (resume, wait) = std::sync::mpsc::channel();
    let db_path = db.clone();
    let import = std::thread::spawn(move || {
        transfer::apply(
            &db_path,
            &plan,
            &[Action::Insert; 150],
            &AtomicBool::new(false),
            |n| {
                if n == 1 || n == 100 {
                    assert!(ready.send(n).is_ok());
                    assert!(wait.recv().is_ok());
                }
            },
        )
    });
    assert_eq!(committed.recv()?, 1);
    let first = classifier.list()?[0].id;
    let tag = classifier.create_label(LabelKind::Tag, "Trial")?;
    classifier.set_membership(tag.id, &[first], true)?;
    resume.send(())?;
    // This edit races the import loop without a paused writer.
    classifier.rename_label(&tag, "Reviewed")?;
    let reached_second_pause = committed.recv();
    if reached_second_pause.is_ok() {
        let works = classifier.list()?;
        assert_eq!(works.len(), 100);
        let group = classifier.create_label(LabelKind::Collection, "Study")?;
        classifier.set_membership(group.id, &[first, works[99].id], true)?;
        resume.send(())?;
    }
    let result = import.join().map_err(|_| "import thread failed")??;
    assert_eq!(reached_second_pause?, 100);
    assert_eq!((result.added, result.pending), (150, 0));
    assert_eq!(classifier.list()?.len(), 150);
    let links: i64 = rusqlite::Connection::open(&db)?.query_row(
        "SELECT count(*) FROM work_labels",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(links, 3);
    Ok(())
}

#[test]
fn edits_trash_or_pdf_changes_to_a_pending_match_invalidate_keep() -> TestResult {
    use reference_storage::{AttachmentMode, AttachmentRole};
    for change in ["edit", "trash", "pdf"] {
        let tmp = tempfile::tempdir()?;
        let db = tmp.path().join("library");
        let file = tmp.path().join("input.ris");
        let library = Library::new(SqliteStore::open(&db)?);
        fs::write(&file, ITEMS)?;
        let plan = preview(&db, &file)?;
        let cancel = AtomicBool::new(false);
        transfer::apply(&db, &plan, &[Action::Insert; 2], &cancel, |_| {})?;
        let second = &library.list()?[1];
        let again = preview(&db, &file)?;
        let update = || -> TestResult {
            // A harmless label write must not mask another change.
            let mut library = Library::new(SqliteStore::open(&db)?);
            library.create_label(LabelKind::Tag, "Tag")?;
            match change {
                "edit" => {
                    let mut updated = second.bibliography.clone();
                    updated.title = "Local changes".into();
                    library.edit(second, &updated)?;
                }
                "trash" => {
                    library.move_to_trash(&[second.id])?;
                }
                _ => {
                    let pdf = tmp.path().join("file.pdf");
                    fs::write(&pdf, b"%PDF-1.7\n")?;
                    SqliteStore::open(&db)?.attach(
                        second.id,
                        pdf,
                        AttachmentRole::Main,
                        AttachmentMode::Managed,
                    )?;
                }
            }
            Ok(())
        };
        let result = transfer::apply(&db, &again, &[Action::Keep; 2], &cancel, |n| {
            if n == 1 {
                assert!(update().is_ok());
            }
        });
        assert!(
            result.is_err_and(|error| error.is_stale_import()),
            "{change}"
        );
        assert_eq!(transfer::history(&db)?[0].pending, 1);
    }
    Ok(())
}

#[test]
fn explicit_separate_for_an_in_file_duplicate_survives_a_label_write() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let file = tmp.path().join("input.ris");
    let library = Library::new(SqliteStore::open(&db)?);
    fs::write(
        &file,
        ITEMS
            .replace("ID  - B", "ID  - A")
            .replace("TI  - Study two", "TI  - Study one\nDO  - 10.1000/AA"),
    )?;
    let plan = preview(&db, &file)?;
    assert_eq!(plan.rows[1].status, Status::Ambiguous);
    let summary = transfer::apply(
        &db,
        &plan,
        &[Action::Insert, Action::Separate],
        &AtomicBool::new(false),
        |n| {
            if n == 1 {
                assert!(
                    SqliteStore::open(&db)
                        .is_ok_and(|s| Library::new(s).create_label(LabelKind::Tag, "New").is_ok())
                );
            }
        },
    )?;
    assert_eq!(summary.added, 2);
    assert_eq!(library.list()?.len(), 2);
    Ok(())
}

#[test]
fn sqlite_contention_is_distinct_from_stale_import_decisions() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let file = tmp.path().join("input.ris");
    let _store = SqliteStore::open(&db)?;
    fs::write(&file, ITEMS)?;
    let plan = preview(&db, &file)?;
    let stale = transfer::apply(&db, &plan, &[], &AtomicBool::new(false), |_| {})
        .err()
        .ok_or("invalid plan accepted")?;
    assert!(stale.is_stale_import());
    assert!(!stale.is_busy());
    let lock = rusqlite::Connection::open(&db)?;
    lock.execute_batch("BEGIN IMMEDIATE")?;
    let other = rusqlite::Connection::open(&db)?;
    other.busy_timeout(std::time::Duration::ZERO)?;
    let busy: StorageError = other
        .execute_batch("BEGIN IMMEDIATE")
        .err()
        .ok_or("writer unexpectedly available")?
        .into();
    assert!(busy.is_busy());
    assert!(!busy.is_stale_import());
    lock.execute_batch("ROLLBACK")?;
    let mut statement = other.prepare("SELECT id FROM labels UNION ALL SELECT 0")?;
    let mut rows = statement.query([])?;
    assert!(rows.next()?.is_some());
    let locked: StorageError = other
        .execute_batch("DROP TABLE labels")
        .err()
        .ok_or("active statement unexpectedly unlocked")?
        .into();
    assert!(locked.is_busy());
    assert!(!StorageError::InvalidField("query").is_busy());
    Ok(())
}

#[test]
fn second_writer_between_rows_cannot_duplicate_a_work_under_a_different_key() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let library = Library::new(SqliteStore::open(&db)?);
    let file = tmp.path().join("input.ris");
    fs::write(
        &file,
        ITEMS.replace("TI  - Study two", "TI  - Study two\nDO  - 10.1000/BB"),
    )?;
    let plan = preview(&db, &file)?;
    let other = tmp.path().join("other.bib");
    fs::write(
        &other,
        "@article{external,title={Study two},doi={https://doi.org/10.1000/bb}}",
    )?;
    let cancel = AtomicBool::new(false);
    let result = transfer::apply(&db, &plan, &[Action::Insert; 2], &cancel, |n| {
        if n == 1 {
            let concurrent = transfer::preview(
                &db,
                &other,
                reference_import::parser(Format::BibTex),
                "other",
                None,
            )
            .and_then(|p| transfer::apply(&db, &p, &[Action::Insert], &cancel, |_| {}));
            assert!(concurrent.is_ok_and(|s| s.added == 1));
        }
    });
    assert!(result.is_err_and(|error| error.is_stale_import()));
    assert_eq!(library.list()?.len(), 2);
    let runs = transfer::history(&db)?;
    assert_eq!((runs[1].added, runs[1].pending), (1, 1));
    assert_eq!(preview(&db, &file)?.rows[1].status, Status::Ambiguous);
    Ok(())
}

#[test]
fn read_only_preview_never_trusts_dirty_or_outdated_search_data() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let _store = SqliteStore::open(&db)?;
    let file = tmp.path().join("input.ris");
    fs::write(&file, ITEMS)?;
    let writer = rusqlite::Connection::open(&db)?;
    writer.execute("INSERT INTO works(citation_key,kind,title,doi) VALUES('other','article-journal','Study one','10.1000/AA')",[])?;
    let bytes = fs::read(&db)?;
    assert!(preview(&db, &file).is_err());
    assert_eq!(bytes, fs::read(&db)?);
    writer.execute_batch("DELETE FROM search_dirty; UPDATE search_state SET revision=0;")?;
    assert!(preview(&db, &file).is_err());
    Ok(())
}

#[test]
fn replay_deduplicates_originals_without_losing_skip_update_or_revert_history() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let library = Library::new(SqliteStore::open(&db)?);
    let file = tmp.path().join("input.ris");
    let run = |title: &str, action| -> TestResult {
        fs::write(
            &file,
            format!("TY  - JOUR\nID  - A\nTI  - {title}\nER  -\n"),
        )?;
        transfer::apply(
            &db,
            &preview(&db, &file)?,
            &[action],
            &AtomicBool::new(false),
            |_| {},
        )?;
        Ok(())
    };
    run("First", Action::Insert)?;
    let id = library.list()?[0].id;
    let original = transfer::original(&db, id)?;
    run("First", Action::Keep)?;
    run("Revised", Action::Skip)?;
    assert_eq!(transfer::original(&db, id)?, original);
    assert_eq!(preview(&db, &file)?.rows[0].status, Status::Changed);
    run("Revised", Action::Update)?;
    assert_ne!(transfer::original(&db, id)?, original);
    run("First", Action::Update)?;
    assert_eq!(transfer::original(&db, id)?, original);
    let conn = rusqlite::Connection::open(&db)?;
    assert_eq!(
        conn.query_row("SELECT count(original) FROM import_lines", [], |r| r
            .get::<_, i64>(0))?,
        2
    );
    assert_eq!(transfer::history(&db)?.len(), 5);
    Ok(())
}

#[test]
fn endnote_accessions_are_matched_by_pmid_and_conflicts_require_review() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let file = tmp.path().join("input.xml");
    let library = Library::new(SqliteStore::open(&db)?);
    fs::write(
        &file,
        r#"<records>
        <record><ref-type>17</ref-type><title>First</title><accession-num>001</accession-num></record>
        <record><ref-type>17</ref-type><title>Conflict</title><accession-num>002</accession-num><pmid>003</pmid></record>
        </records>"#,
    )?;
    let plan = transfer::preview(
        &db,
        &file,
        reference_import::parser(Format::EndNoteXml),
        "test",
        None,
    )?;
    assert_eq!(plan.rows[0].status, Status::New);
    assert_eq!(plan.rows[1].status, Status::Ambiguous);
    transfer::apply(
        &db,
        &plan,
        &[Action::Insert, Action::Skip],
        &AtomicBool::new(false),
        |_| {},
    )?;
    let saved = library.list()?;
    assert_eq!(saved[0].bibliography.pmid.as_deref(), Some("001"));
    fs::write(
        &file,
        "<record><ref-type>17</ref-type><title>Another title</title><pmid>001</pmid></record>",
    )?;
    let other = transfer::preview(
        &db,
        &file,
        reference_import::parser(Format::EndNoteXml),
        "another",
        None,
    )?;
    assert_eq!(other.rows[0].status, Status::Ambiguous);
    assert_eq!(other.rows[0].existing.as_ref(), Some(&saved[0]));
    Ok(())
}

#[test]
fn unrecognized_types_and_conflicting_identifiers_require_a_decision() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let _store = SqliteStore::open(&db)?;
    let file = tmp.path().join("input.bib");
    fs::write(
        &file,
        r#"
    @unknown{a,title={Unrecognized}}
    @article{b,title={Two DOIs},doi={10.1000/1},doi={10.1000/2}}
    @article{c,title={Two PMIDs},pmid={100},pmid={200}}
    @article{d,title={Shared DOI},doi={10.1000/3},pmid={300}}
    @article{e,title={Other PMID},doi={https://doi.org/10.1000/3},pmid={400}}
    @article{f,title={Shared PMID},doi={10.1000/4},pmid={500}}
    @article{g,title={Other DOI},doi={10.1000/5},pmid={500}}
    "#,
    )?;
    let plan = transfer::preview(
        &db,
        &file,
        reference_import::parser(Format::BibTex),
        "test",
        None,
    )?;
    assert_eq!(
        plan.rows.iter().map(|r| r.status).collect::<Vec<_>>(),
        vec![Status::Ambiguous; 7]
    );
    let repeated = &plan.rows[2].record.work;
    assert_eq!(repeated.pmid.as_deref(), Some("100"));
    assert!(
        repeated
            .metadata
            .iter()
            .any(|field| field.name == "pmid" && field.value == "200")
    );
    Ok(())
}

#[test]
fn conflicting_identifiers_for_one_source_record_require_review_on_both_rows() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let _store = SqliteStore::open(&db)?;
    let input = tmp.path().join("input.ris");
    fs::write(
        &input,
        ITEMS.replace("ID  - B", "ID  - A\nDO  - 10.1000/DIFFERENT"),
    )?;
    let rows = preview(&db, &input)?.rows;
    assert_eq!([rows[0].status, rows[1].status], [Status::Ambiguous; 2]);
    Ok(())
}

#[test]
fn missing_library_at_confirmation_is_not_replaced_with_an_empty_one() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    drop(SqliteStore::open(&db)?);
    let input = tmp.path().join("input.ris");
    fs::write(&input, ITEMS)?;
    let plan = preview(&db, &input)?;
    fs::rename(&db, tmp.path().join("moved"))?;
    assert!(
        transfer::apply(
            &db,
            &plan,
            &[Action::Insert; 2],
            &AtomicBool::new(false),
            |_| {}
        )
        .is_err()
    );
    assert!(!db.exists());
    Ok(())
}

fn replay_separated_sources(format: Format, data: &str) -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let file = tmp.path().join("input");
    let library = Library::new(SqliteStore::open(&db)?);
    fs::write(&file, data)?;
    let read = || {
        transfer::preview(
            &db,
            &file,
            reference_import::parser(format),
            "same-source",
            None,
        )
    };
    let first = read()?;
    assert_eq!(first.rows.len(), 2);
    let cancel = AtomicBool::new(false);
    let saved = transfer::apply(
        &db,
        &first,
        &[Action::Insert, Action::Separate],
        &cancel,
        |_| {},
    )?;
    assert_eq!(saved.added, 2);
    let records = library.list()?;
    let replay = read()?;
    assert_eq!(replay.rows.len(), 2);
    for row in &replay.rows {
        // An ambiguous replay can be held for review. Never offer a write
        // to a different work solely because its source ID was seen last.
        if row.status == Status::Ambiguous {
            continue;
        }
        let expected = records
            .iter()
            .find(|r| r.bibliography.title == row.record.work.title)
            .ok_or("missing original")?;
        assert_eq!(
            row.existing.as_ref().map(|r| r.id),
            Some(expected.id),
            "{}",
            row.record.work.title
        );
        assert_eq!(row.status, Status::Existing);
    }
    Ok(())
}

#[test]
fn review041_ris_replays_each_separated_source_on_its_own_work() -> TestResult {
    replay_separated_sources(
        Format::Ris,
        "TY  - JOUR\nID  - A\nTI  - Alpha\nER  -\nTY  - JOUR\nID  - A\nTI  - Beta\nER  -\n",
    )
}

#[test]
fn review041_endnote_replays_each_separated_source_on_its_own_work() -> TestResult {
    let record = r#"<record><rec-number>31</rec-number>
    <foreign-keys><key app="EN" db-id="Demo">31</key></foreign-keys>
    <ref-type name="Journal Article">17</ref-type><titles><title>Alpha</title></titles></record>"#;
    let second = record.replace("Alpha", "Beta");
    replay_separated_sources(
        Format::EndNoteXml,
        &format!("<xml><records>{record}{second}</records></xml>"),
    )
}

#[test]
fn review041_bibtex_referenced_macro_change_is_visible_on_replay() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let file = tmp.path().join("input.bib");
    let _store = SqliteStore::open(&db)?;
    let data = "@string{j=\"Old\"}\n@article{k,title={Study},journal=j}\n";
    fs::write(&file, data)?;
    let read = || {
        transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::BibTex),
            "test",
            None,
        )
    };
    transfer::apply(
        &db,
        &read()?,
        &[Action::Insert],
        &AtomicBool::new(false),
        |_| {},
    )?;
    fs::write(&file, data.replace("Old", "New"))?;
    let replay = read()?;
    let row = &replay.rows[0];
    assert_eq!(row.record.work.container_title.as_deref(), Some("New"));
    assert_eq!(
        row.existing
            .as_ref()
            .and_then(|w| w.bibliography.container_title.as_deref()),
        Some("Old")
    );
    assert_eq!(row.status, Status::Changed);
    Ok(())
}

const ALPHA: &str = "TY  - JOUR\nID  - A\nTI  - Alpha\nER  -\n";
const BETA: &str = "TY  - JOUR\nID  - A\nTI  - Beta\nER  -\n";

#[test]
fn separated_history_survives_reorder_edits_stale_confirm_and_deletion() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let file = dir.path().join("records.ris");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let cancel = AtomicBool::new(false);
    fs::write(&file, format!("{ALPHA}{BETA}"))?;
    transfer::apply(
        &db,
        &preview(&db, &file)?,
        &[Action::Insert, Action::Separate],
        &cancel,
        |_| {},
    )?;
    let saved = library.list()?;
    let (alpha, beta) = (&saved[0], &saved[1]);
    fs::write(&file, format!("{BETA}{ALPHA}"))?;
    let reversed = preview(&db, &file)?;
    for (row, expected) in reversed.rows.iter().zip([beta, alpha]) {
        assert_eq!(row.status, Status::Existing);
        assert_eq!(row.existing.as_ref(), Some(expected));
        assert_eq!(row.key, expected.citation_key.as_str());
    }
    transfer::apply(&db, &reversed, &[Action::Keep; 2], &cancel, |_| {})?;
    fs::write(&file, ALPHA.replace("Alpha", "Revised"))?;
    let unknown = preview(&db, &file)?;
    assert_eq!(unknown.rows[0].status, Status::Ambiguous);
    assert!(unknown.rows[0].existing.is_none());
    assert!(transfer::apply(&db, &unknown, &[Action::Update], &cancel, |_| {}).is_err());
    assert_eq!(library.list()?, saved);

    fs::write(&file, format!("{ALPHA}{BETA}"))?;
    let stale = preview(&db, &file)?;
    let mut local = alpha.bibliography.clone();
    local.title = "Local".into();
    library.edit(alpha, &local)?;
    assert!(transfer::apply(&db, &stale, &[Action::Keep; 2], &cancel, |_| {}).is_err());
    let fresh = preview(&db, &file)?;
    assert_eq!(fresh.rows[0].status, Status::Existing);
    assert_eq!(
        fresh.rows[0].existing.as_ref().map(|r| &r.bibliography),
        Some(&local)
    );
    library.move_to_trash(&[alpha.id])?;
    assert_eq!(preview(&db, &file)?.rows[0].status, Status::Trashed);
    let conn = rusqlite::Connection::open(&db)?;
    library.delete_permanently(&[reference_application::TrashEntry {
        work_id: alpha.id,
        id: conn.query_row("SELECT id FROM trash", [], |r| r.get(0))?,
    }])?;
    let replay = preview(&db, &file)?;
    assert_eq!(replay.rows[0].status, Status::Trashed);
    assert!(replay.rows[0].existing.is_none());
    assert_eq!(replay.rows[1].status, Status::Existing);
    assert_eq!(replay.rows[1].existing.as_ref(), Some(beta));
    Ok(())
}

#[test]
fn a_repeated_source_never_offers_to_replace_the_only_prior_before_its_exact_replay() -> TestResult
{
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let file = dir.path().join("records.ris");
    let _store = SqliteStore::open(&db)?;
    fs::write(&file, ALPHA)?;
    let cancel = AtomicBool::new(false);
    transfer::apply(
        &db,
        &preview(&db, &file)?,
        &[Action::Insert],
        &cancel,
        |_| {},
    )?;
    fs::write(&file, format!("{BETA}{ALPHA}"))?;
    let rows = preview(&db, &file)?.rows;
    assert_eq!(rows[0].status, Status::Ambiguous);
    assert_eq!(rows[1].status, Status::Existing);
    Ok(())
}

#[test]
fn identical_separated_sources_are_not_disambiguated_by_insertion_order() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let file = dir.path().join("records.ris");
    let _store = SqliteStore::open(&db)?;
    fs::write(&file, format!("{ALPHA}{ALPHA}"))?;
    transfer::apply(
        &db,
        &preview(&db, &file)?,
        &[Action::Insert, Action::Separate],
        &AtomicBool::new(false),
        |_| {},
    )?;
    fs::write(&file, ALPHA)?;
    let replay = preview(&db, &file)?;
    assert_eq!(replay.rows[0].status, Status::Ambiguous);
    assert!(replay.rows[0].existing.is_none());
    Ok(())
}

#[test]
fn expanded_bibtex_values_drive_replay_without_changing_raw_entries_or_legacy_keys() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let file = dir.path().join("input.bib");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let entry = "@article{k,title={Study},journal=j,year=2020}";
    let data = format!(
        "@string{{p=\"Old\"}}\n@string{{j=p # \" Journal\"}}\n@string{{unused=\"One\"}}\n{entry}"
    );
    let read = || {
        transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::BibTex),
            "test",
            None,
        )
    };
    let cancel = AtomicBool::new(false);
    fs::write(&file, &data)?;
    let first = read()?;
    assert_eq!(first.rows[0].record.raw, entry);
    transfer::apply(&db, &first, &[Action::Insert], &cancel, |_| {})?;
    let item = library.list()?.remove(0);
    let mut local = item.bibliography.clone();
    local.title = "Private".into();
    library.edit(&item, &local)?;
    fs::write(&file, data.replace("One", "Two"))?;
    let unchanged = read()?;
    assert_eq!(unchanged.rows[0].status, Status::Existing);
    assert_eq!(unchanged.rows[0].key, "k");
    fs::write(&file, data.replace("Old", "New"))?;
    assert_eq!(read()?.rows[0].status, Status::Changed);
    // Simulate a pre-upgrade entry with a fingerprint of the raw record only.
    let conn = rusqlite::Connection::open(&db)?;
    use sha2::{Digest, Sha256};
    let legacy: String = Sha256::digest(entry.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    conn.execute("UPDATE import_lines SET fingerprint=?1", [legacy])?;
    let upgraded = read()?;
    assert_eq!(upgraded.rows[0].status, Status::Changed);
    assert_eq!(
        upgraded.rows[0].existing.as_ref().map(|r| r.id),
        Some(item.id)
    );
    transfer::apply(&db, &upgraded, &[Action::Keep], &cancel, |_| {})?;
    assert_eq!(read()?.rows[0].status, Status::Existing);
    assert_eq!(library.list()?[0].bibliography, local);
    assert_eq!(transfer::original(&db, item.id)?.as_deref(), Some(entry));
    Ok(())
}

#[test]
fn conflicting_writes_to_the_same_target_stop_before_batch_or_attachment_writes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let file = dir.path().join("input.ris");
    let library = Library::new(SqliteStore::open(&db)?);
    let cancel = AtomicBool::new(false);
    let alias = ALPHA.replace("ID  - A", "ID  - B");
    for (input, action) in [(ALPHA, Action::Insert), (alias.as_str(), Action::Keep)] {
        fs::write(&file, input)?;
        transfer::apply(&db, &preview(&db, &file)?, &[action], &cancel, |_| {})?;
    }
    let saved = library.list()?;
    let history = transfer::history(&db)?;
    fs::write(&file, format!("{BETA}{alias}"))?;
    let plan = preview(&db, &file)?;
    assert_eq!(plan.rows[0].status, Status::Changed);
    assert_eq!(plan.rows[1].status, Status::Existing);
    assert!(transfer::apply(&db, &plan, &[Action::Update, Action::Keep], &cancel, |_| {}).is_err());
    assert_eq!(transfer::history(&db)?, history);
    assert_eq!(library.list()?, saved);
    Ok(())
}

use transfer::{Field, Selection, Selections};

fn selected_metadata(row: &transfer::PreviewRow, name: &str, value: &str) -> TestResult<Field> {
    Ok(Field::Metadata(
        row.record
            .work
            .metadata
            .iter()
            .position(|m| m.name == name && m.value == value)
            .ok_or("missing source field")?,
    ))
}

#[test]
fn reconcile_preserves_private_fields_and_allows_individual_keyword_and_title_choices() -> TestResult
{
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let file = dir.path().join("records.ris");
    let library = Library::new(SqliteStore::open(&db)?);
    let cancel = AtomicBool::new(false);
    fs::write(
        &file,
        ALPHA.replace("ER  -", "N1  - Private\nKW  - Local\nVL  - 3\nER  -"),
    )?;
    transfer::apply(
        &db,
        &preview(&db, &file)?,
        &[Action::Insert],
        &cancel,
        |_| {},
    )?;
    let saved = library.list()?.remove(0);
    fs::write(&file, BETA.replace("ER  -","KW  - Local\nKW  - First\nKW  - Second\nN1  - Incoming\nVL  - 4\nAB  - New abstract\nER  -"))?;
    let plan = preview(&db, &file)?;
    let row = &plan.rows[0];
    let mut selected = row.fill_blanks();
    assert_eq!(selected, Selection::from([Field::Abstract]));
    selected.extend([
        Field::Title,
        selected_metadata(row, "keyword", "Second")?,
        selected_metadata(row, "volume", "4")?,
    ]);
    let result = row.reconciled(&selected)?;
    assert_eq!(result.title, "Beta");
    assert_eq!(result.abstract_text.as_deref(), Some("New abstract"));
    let values = |name: &str| {
        result
            .metadata
            .iter()
            .filter(|f| f.name == name)
            .map(|f| f.value.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(values("keyword"), ["Local", "Second"]);
    assert_eq!(values("notes"), ["Private"]);
    assert_eq!(values("volume"), ["4"]);
    assert_eq!(library.list()?, std::slice::from_ref(&saved));
    let changes = Selections::from([(0, selected)]);
    let summary =
        transfer::apply_with_fields(&db, &plan, &[Action::Reconcile], &changes, &cancel, |_| {})?;
    assert_eq!((summary.matched, summary.updated, summary.added), (1, 1, 0));
    let after = library.list()?.remove(0);
    assert_eq!(after.bibliography, result);
    assert_eq!(
        (after.id, after.citation_key),
        (saved.id, saved.citation_key)
    );
    let replay = preview(&db, &file)?;
    assert_eq!(replay.rows[0].status, Status::Existing);
    assert!(replay.rows[0].fill_blanks().is_empty());
    assert!(
        replay.rows[0]
            .reconciled(&Selection::from([selected_metadata(
                row, "keyword", "Second"
            )?]))
            .is_err()
    );
    Ok(())
}

#[test]
fn cross_format_enrichment_uses_unambiguous_ids_and_relinks_affiliations() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let file = dir.path().join("records");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let cancel = AtomicBool::new(false);
    let source = "TY  - JOUR\nID  - X\nTI  - Local\nDO  - https://doi.org/10.1000/Alpha\nAU  - Li, Jin\nAU  - Mori, Rei\nER  -\n";
    fs::write(&file, source)?;
    transfer::apply(
        &db,
        &preview(&db, &file)?,
        &[Action::Insert],
        &cancel,
        |_| {},
    )?;
    let before = library.list()?.remove(0);
    let mut work = before.bibliography.clone();
    work.metadata.push(reference_domain::MetadataField {
        name: "affiliation".into(),
        value: "Local lab".into(),
        author: Some(0),
    });
    library.edit(&before, &work)?;
    let incoming = "PMID- 42\nTI  - Alpha\nFAU - Mori, Rei\nAD  - Overseas\nFAU - Li, Jin\nAD  - New lab\nAID - 10.1000/alpha [doi]\n";
    fs::write(&file, incoming)?;
    let read = || {
        transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Nbib),
            "pubmed",
            None,
        )
    };
    let plan = read()?;
    let row = &plan.rows[0];
    assert_eq!(row.status, Status::Ambiguous);
    let mut choices = row.fill_blanks();
    assert_eq!(
        choices,
        Selection::from([
            Field::Pmid,
            selected_metadata(row, "affiliation", "Overseas")?
        ])
    );
    let filled = row.reconciled(&choices)?;
    assert_eq!(filled.title, "Local");
    assert_eq!(filled.authors, work.authors);
    assert_eq!(
        filled.metadata.last().ok_or("new affiliation")?.author,
        Some(1)
    );
    choices.extend([
        Field::Authors,
        selected_metadata(row, "affiliation", "New lab")?,
    ]);
    let merged = row.reconciled(&choices)?;
    assert_eq!(merged.authors, row.record.work.authors);
    assert_eq!(merged.doi, work.doi);
    assert_eq!(
        merged
            .metadata
            .iter()
            .filter(|m| m.name == "affiliation")
            .map(|m| (m.author, m.value.as_str()))
            .collect::<Vec<_>>(),
        [
            (Some(1), "Local lab"),
            (Some(0), "Overseas"),
            (Some(1), "New lab")
        ]
    );
    let changes = Selections::from([(0, choices)]);
    transfer::apply_with_fields(&db, &plan, &[Action::Reconcile], &changes, &cancel, |_| {})?;
    assert_eq!(library.list()?.len(), 1);
    assert_eq!(library.list()?[0].bibliography, merged);
    assert_eq!(read()?.rows[0].status, Status::Existing);
    assert_eq!(
        transfer::original(&db, before.id)?.as_deref(),
        Some(incoming)
    );
    for invalid in [
        incoming.replace("FAU - Li, Jin\n", ""),
        incoming.replace("FAU - Li, Jin", "FAU - Li, Jin\nFAU - Li, Jin"),
    ] {
        fs::write(&file, invalid)?;
        let replay = read()?;
        assert!(
            replay.rows[0]
                .reconciled(&Selection::from([Field::Authors]))
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn reconciliation_rejects_weak_or_conflicting_matches_stale_decisions_and_forged_fields()
-> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let file = dir.path().join("records");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let cancel = AtomicBool::new(false);
    let bib = "@article{k,title={Article},pmid={42},doi={10.1000/a}}";
    fs::write(&file, bib)?;
    let plan = transfer::preview(
        &db,
        &file,
        reference_import::parser(Format::BibTex),
        "source",
        None,
    )?;
    transfer::apply(&db, &plan, &[Action::Insert], &cancel, |_| {})?;
    let read = || {
        transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            "another-source",
            None,
        )
    };
    let selections = Selections::from([(0, Selection::from([Field::Abstract]))]);
    for id in [
        "",
        "DO  - 10.1000/b\n",
        "DO  - 10.1000/a\nDO  - 10.1000/b\n",
    ] {
        fs::write(
            &file,
            format!("TY  - JOUR\nTI  - Article\n{id}AB  - Incoming\nER  -\n"),
        )?;
        let plan = read()?;
        assert!(plan.rows[0].fill_blanks().is_empty());
        assert!(
            transfer::apply_with_fields(
                &db,
                &plan,
                &[Action::Reconcile],
                &selections,
                &cancel,
                |_| {}
            )
            .is_err()
        );
    }
    fs::write(
        &file,
        "TY  - JOUR\nTI  - Article\nDO  - 10.1000/a\nAB  - Incoming\nER  -\n",
    )?;
    let plan = read()?;
    assert!(plan.rows[0].fill_blanks().contains(&Field::Abstract));
    for fields in [
        Selection::new(),
        Selection::from([Field::Metadata(999)]),
        Selection::from([Field::Doi]),
    ] {
        assert!(
            transfer::apply_with_fields(
                &db,
                &plan,
                &[Action::Reconcile],
                &Selections::from([(0, fields)]),
                &cancel,
                |_| {}
            )
            .is_err()
        );
    }
    assert!(transfer::apply(&db, &plan, &[Action::Reconcile], &cancel, |_| {}).is_err());
    let item = library.list()?.remove(0);
    let mut changed = item.bibliography.clone();
    changed.title = "Changed elsewhere".into();
    library.edit(&item, &changed)?;
    assert!(
        transfer::apply_with_fields(
            &db,
            &plan,
            &[Action::Reconcile],
            &selections,
            &cancel,
            |_| {}
        )
        .is_err()
    );
    assert_eq!(library.list()?[0].bibliography, changed);
    assert_eq!(transfer::history(&db)?.len(), 1);
    Ok(())
}

#[test]
fn a_local_conflicting_identifier_cannot_be_enriched_by_only_its_first_doi() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let file = dir.path().join("source");
    let library = Library::new(SqliteStore::open(&db)?);
    let cancel = AtomicBool::new(false);
    fs::write(
        &file,
        "TY  - JOUR\nTI  - First\nDO  - 10.0000/one\nDO  - 10.0000/two\nER  -\n",
    )?;
    transfer::apply(
        &db,
        &preview(&db, &file)?,
        &[Action::Separate],
        &cancel,
        |_| {},
    )?;
    let before = library.list()?;
    fs::write(
        &file,
        "PMID- 456\nTI  - Incoming\nAID - 10.0000/one [doi]\n",
    )?;
    let plan = transfer::preview(
        &db,
        &file,
        reference_import::parser(Format::Nbib),
        "incoming",
        None,
    )?;
    assert_eq!(plan.rows[0].status, Status::Ambiguous);
    assert!(plan.rows[0].fill_blanks().is_empty());
    assert!(plan.rows[0].changes(&Selection::new()).is_empty());
    assert!(
        transfer::apply_with_fields(
            &db,
            &plan,
            &[Action::Reconcile],
            &Selections::from([(0, Selection::from([Field::Pmid]))]),
            &cancel,
            |_| {}
        )
        .is_err()
    );
    assert_eq!(library.list()?, before);
    Ok(())
}

#[test]
fn same_name_authors_keep_source_positions_only_when_adopting_the_complete_list() -> TestResult {
    let incoming = reference_import::parse(
        Format::Nbib,
        b"PMID- 90\nTI  - Example\nFAU - Kim, Jun\nAD  - Lab A\nFAU - Kim, Jun\nAD  - Lab B\n",
    )?
    .remove(0)
    .work;
    let mut current = incoming.clone();
    current.metadata.clear();
    assert_eq!(transfer::fill_missing(&current, &incoming), current);
    current.authors.clear();
    assert_eq!(transfer::fill_missing(&current, &incoming), incoming);
    Ok(())
}

#[test]
fn one_downloaded_record_uses_the_normal_preview_without_writing_a_source_file() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let read = |data: &str| {
        transfer::preview_download(
            &db,
            data.as_bytes().to_vec(),
            reference_import::parser(Format::Ris),
            "Crossref",
            "",
        )
    };
    let bytes = "TY  - JOUR\nTI  - Original\nDO  - 10.1234/sample\nL1  - local.pdf\nER  -\n";
    let before = fs::read(&db)?;
    assert!(read(&bytes.repeat(2)).is_err());
    assert!(read("bad response").is_err());
    let preview = read(bytes)?;
    assert_eq!(preview.rows[0].status, Status::New);
    assert!(preview.rows[0].record.attachments.is_empty());
    assert_eq!(before, fs::read(&db)?);
    assert_eq!(fs::read_dir(tmp.path())?.count(), 1);
    let cancel = AtomicBool::new(false);
    let mut tampered = preview.clone();
    tampered.rows[0].record.work.title = "Unexpected".into();
    assert!(transfer::apply(&db, &tampered, &[Action::Insert], &cancel, |_| {}).is_err());
    assert!(library.list()?.is_empty());
    assert_eq!(
        transfer::apply(&db, &preview, &[Action::Insert], &cancel, |_| {})?.added,
        1
    );
    assert!(transfer::apply(&db, &preview, &[Action::Insert], &cancel, |_| {}).is_err());
    let again = read(bytes)?;
    assert_eq!(again.rows[0].status, Status::Existing);
    let saved = &library.list()?[0];
    assert_eq!(transfer::original(&db, saved.id)?.as_deref(), Some(bytes));
    let revised = read(&bytes.replace("Original", "Revised"))?;
    assert_eq!(
        revised.rows[0].existing.as_ref().map(|r| r.id),
        Some(saved.id)
    );
    assert_eq!(revised.rows[0].status, Status::Changed);
    assert!(
        !revised.rows[0]
            .changes(&transfer::Selection::new())
            .is_empty()
    );
    let mut local = saved.bibliography.clone();
    local.title = "Local".into();
    library.edit(saved, &local)?;
    assert!(transfer::apply(&db, &again, &[Action::Keep], &cancel, |_| {}).is_err());
    assert_eq!(transfer::history(&db)?.len(), 1);
    assert_eq!(library.list()?[0].bibliography, local);
    Ok(())
}

#[test]
fn deliberate_skip_is_not_pending_or_resumed_after_restart() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("db");
    let file = tmp.path().join("input.ris");
    drop(SqliteStore::open(&db)?);
    fs::write(&file, ITEMS)?;
    let result = transfer::apply(
        &db,
        &preview(&db, &file)?,
        &[Action::Insert, Action::Skip],
        &AtomicBool::new(false),
        |_| {},
    )?;
    assert_eq!(result.pending, 0);
    assert_eq!(transfer::history(&db)?, [result]);
    Ok(())
}
#[test]
fn resume_only_previews_unfinished_rows_and_rechecks_the_source_and_batch() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("db");
    let file = tmp.path().join("input.ris");
    let library = Library::new(SqliteStore::open(&db)?);
    let third = "TY  - JOUR\nID  - C\nTI  - Study three\nER  -\n";
    let input = format!("{ITEMS}{third}");
    fs::write(&file, &input)?;
    let cancel = AtomicBool::new(false);
    let first = transfer::apply(
        &db,
        &preview(&db, &file)?,
        &[Action::Insert, Action::Skip, Action::Insert],
        &cancel,
        |n| cancel.store(n == 2, Ordering::Relaxed),
    )?;
    assert_eq!((first.added, first.skipped, first.pending), (1, 1, 1));
    assert!(first.stopped);
    assert_eq!(first.source, "test");
    assert!(!first.started.is_empty());
    assert_eq!(transfer::history(&db)?, std::slice::from_ref(&first));
    let resume = preview(&db, &file)?.resume(first.batch)?;
    assert_eq!(resume.rows.len(), 1);
    assert_eq!(resume.rows[0].record.work.title, "Study three");
    assert!(
        transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            "other",
            None
        )?
        .resume(first.batch)
        .is_err()
    );
    fs::write(&file, input.replace("two", "changed"))?;
    assert!(preview(&db, &file)?.resume(first.batch).is_err());
    assert!(
        transfer::apply(
            &db,
            &resume,
            &[Action::Insert],
            &AtomicBool::new(false),
            |_| {}
        )
        .is_err()
    );
    fs::write(&file, &input)?;
    let second = transfer::apply(&db, &resume, &[Action::Insert], &cancel, |_| {})?;
    assert_eq!(second.resumed_from, Some(first.batch));
    assert_eq!(second.pending, 1);
    assert!(preview(&db, &file)?.resume(first.batch).is_err());
    let last = preview(&db, &file)?.resume(second.batch)?;
    assert_eq!(last.rows.len(), 1);
    assert_eq!(last.rows[0].record.work.title, "Study three");
    cancel.store(false, Ordering::Relaxed);
    let done = transfer::apply(&db, &last, &[Action::Insert], &cancel, |_| {})?;
    assert_eq!(
        (done.total, done.added, done.pending, done.skipped),
        (1, 1, 0, 0)
    );
    assert!(!done.stopped);
    assert_eq!(library.list()?.len(), 2);
    assert!(preview(&db, &file)?.resume(done.batch).is_err());
    Ok(())
}

#[test]
fn pdf_only_resume_keeps_local_edits_and_ignores_completed_records() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("db");
    let file = tmp.path().join("input.ris");
    let mut library = Library::new(SqliteStore::open(&db)?);
    fs::write(&file, ITEMS.replacen("ER  -", "L1  - a.pdf\nER  -", 1))?;
    let cancel = AtomicBool::new(false);
    let initial = transfer::apply(
        &db,
        &preview(&db, &file)?,
        &[Action::Insert; 2],
        &cancel,
        |_| {},
    )?;
    assert_eq!((initial.added, initial.missing), (2, 1));
    let row = library.list()?.remove(0);
    let mut work = row.bibliography.clone();
    work.title = "Local revision".into();
    library.edit(&row, &work)?;
    fs::write(tmp.path().join("a.pdf"), b"%PDF-1.5 recovered")?;
    let resumed = transfer::preview(
        &db,
        &file,
        reference_import::parser(Format::Ris),
        "test",
        Some(tmp.path()),
    )?
    .resume(initial.batch)?;
    assert_eq!(resumed.rows.len(), 1);
    assert!(resumed.pdf_retry(0));
    assert!(transfer::apply(&db, &resumed, &[Action::Update], &cancel, |_| {}).is_err());
    let done = transfer::apply(&db, &resumed, &[Action::Keep], &cancel, |_| {})?;
    assert_eq!((done.added, done.attached, done.pending), (0, 1, 0));
    assert_eq!(library.list()?[0].bibliography, work);
    assert_eq!(library.list()?.len(), 2);
    Ok(())
}

#[test]
fn legacy_history_preserves_skip_and_marks_pdf_outcomes_unknown() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("db");
    let file = tmp.path().join("input.ris");
    drop(SqliteStore::open(&db)?);
    fs::write(&file, ITEMS)?;
    let cancel = AtomicBool::new(false);
    let initial = transfer::apply(
        &db,
        &preview(&db, &file)?,
        &[Action::Skip, Action::Insert],
        &cancel,
        |_| {
            cancel.store(true, Ordering::Relaxed);
        },
    )?;
    let conn = rusqlite::Connection::open(&db)?;
    conn.execute_batch("DROP TABLE scrinium_import_progress")?;
    let legacy = transfer::history(&db)?.remove(0);
    assert!(legacy.legacy);
    assert_eq!((legacy.skipped, legacy.pending), (1, 1));
    let resumed = preview(&db, &file)?.resume(initial.batch)?;
    assert_eq!(resumed.rows.len(), 1);
    cancel.store(false, Ordering::Relaxed);
    let completion = transfer::apply(&db, &resumed, &[Action::Insert], &cancel, |_| {})?;
    assert_eq!(transfer::history(&db)?, [completion, legacy]);
    Ok(())
}

#[test]
fn old_endnote_accession_requires_explicit_approval_for_the_reviewed_record() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library.sqlite3");
    let file = root.join("study.xml");
    let mut library = Library::new(SqliteStore::open(&db)?);
    fs::write(
        &file,
        "<record><ref-type>17</ref-type><title>Study</title><accession-num>PMID: \u{ff10}123</accession-num></record>",
    )?;
    let cancel = AtomicBool::new(false);
    let input = transfer::preview(
        &db,
        &file,
        reference_import::parser(Format::EndNoteXml),
        "source",
        None,
    )?;
    transfer::apply(&db, &input, &[Action::Insert], &cancel, |_| {})?;
    assert!(transfer::next_accession(&db, None, reference_import::parse)?.is_none());
    let old = library.list()?.remove(0);
    let mut legacy = old.bibliography.clone();
    legacy.pmid = None;
    library.edit(&old, &legacy)?;
    library.register("manual", &legacy)?;
    let candidate =
        transfer::next_accession(&db, None, reference_import::parse)?.ok_or("missing candidate")?;
    assert_eq!(candidate.pmid(), "0123");
    assert_eq!(candidate.reference().bibliography, legacy);
    assert!(transfer::next_accession(&db, Some(old.id), reference_import::parse)?.is_none());
    let local = library.list()?.remove(0);
    legacy.title = "Edited study".into();
    library.edit(&local, &legacy)?;
    assert!(candidate.approve(&db).is_err());
    let candidate =
        transfer::next_accession(&db, None, reference_import::parse)?.ok_or("new candidate")?;
    candidate.approve(&db)?;
    legacy.pmid = Some("0123".into());
    assert_eq!(library.list()?[0].bibliography, legacy);
    assert!(transfer::next_accession(&db, None, reference_import::parse)?.is_none());
    assert!(candidate.approve(&db).is_err());
    Ok(())
}

#[test]
fn endnote_accession_proof_tracks_the_value_across_unrelated_updates() -> TestResult {
    use transfer::{Field, Selection, Selections};

    for first_endnote in [false, true] {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let mut library = Library::new(SqliteStore::open(&db)?);
        let file = dir.path().join("input");
        let read = |endnote: bool, initial: bool| -> TestResult<transfer::Preview> {
            let (text, format) = if endnote {
                let field = if initial {
                    "<accession-num>12345</accession-num>"
                } else {
                    "<abstract>New</abstract>"
                };
                (
                    format!(
                        "<record><ref-type>17</ref-type><title>Trial</title><doi>10.1000/trial</doi>{field}</record>"
                    ),
                    Format::EndNoteXml,
                )
            } else {
                let field = if initial { "AN  - 12345" } else { "AB  - New" };
                (
                    format!("TY  - JOUR\nTI  - Trial\nDO  - 10.1000/trial\n{field}\nER  -\n"),
                    Format::Ris,
                )
            };
            fs::write(&file, text)?;
            Ok(transfer::preview(
                &db,
                &file,
                reference_import::parser(format),
                "records",
                None,
            )?)
        };
        let cancel = AtomicBool::new(false);
        transfer::apply(
            &db,
            &read(first_endnote, true)?,
            &[Action::Insert],
            &cancel,
            |_| {},
        )?;
        let old = library.list()?.remove(0);
        if first_endnote {
            let mut legacy = old.bibliography.clone();
            legacy.pmid = None;
            library.edit(&old, &legacy)?;
        }
        let plan = read(!first_endnote, false)?;
        let choices = Selections::from([(0, Selection::from([Field::Abstract]))]);
        transfer::apply_with_fields(&db, &plan, &[Action::Reconcile], &choices, &cancel, |_| {})?;
        let saved = library.list()?.remove(0);
        assert_eq!(saved.bibliography.abstract_text.as_deref(), Some("New"));
        let proposal = transfer::next_accession(&db, None, reference_import::parse)?;
        assert_eq!(
            proposal.as_ref().map(|p| p.pmid()),
            first_endnote.then_some("12345")
        );
        if let Some(proposal) = proposal {
            proposal.approve(&db)?;
            assert_eq!(
                library.list()?[0].bibliography.pmid.as_deref(),
                Some("12345")
            );
        }
    }
    Ok(())
}

#[test]
fn endnote_accessions_need_the_original_field_at_preview_and_approval() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let file = dir.path().join("input.xml");
    fs::write(
        &file,
        "<record><ref-type>17</ref-type><title>Trial</title><accession-num>12345</accession-num></record>",
    )?;
    let plan = transfer::preview(
        &db,
        &file,
        reference_import::parser(Format::EndNoteXml),
        "records",
        None,
    )?;
    transfer::apply(
        &db,
        &plan,
        &[Action::Insert],
        &AtomicBool::new(false),
        |_| {},
    )?;
    let saved = library.list()?.remove(0);
    let mut edited = saved.bibliography.clone();
    edited.pmid = None;
    let index = edited
        .metadata
        .iter()
        .position(|field| field.name == "accession-number")
        .ok_or("no accession")?;
    edited.metadata[index].value = "98765".into();
    library.edit(&saved, &edited)?;
    assert!(transfer::next_accession(&db, None, reference_import::parse)?.is_none());
    edited
        .metadata
        .push(saved.bibliography.metadata[index].clone());
    library.edit(&library.list()?.remove(0), &edited)?;
    assert!(transfer::next_accession(&db, None, reference_import::parse)?.is_none());
    edited.metadata.remove(index);
    library.edit(&library.list()?.remove(0), &edited)?;
    let candidate =
        transfer::next_accession(&db, None, reference_import::parse)?.ok_or("missing candidate")?;
    rusqlite::Connection::open(&db)?.execute("UPDATE import_lines SET original=NULL", [])?;
    assert!(candidate.approve(&db).is_err());
    assert!(transfer::next_accession(&db, None, reference_import::parse)?.is_none());
    assert!(library.list()?[0].bibliography.pmid.is_none());
    Ok(())
}

#[test]
fn interrupted_import_recovers_only_committed_lines() -> TestResult {
    use transfer::PendingIndex;
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let file = tmp.path().join("input.ris");
    SqliteStore::open(&db)?;
    fs::write(&file, ITEMS)?;
    let cancel = AtomicBool::new(false);
    let plan = preview(&db, &file)?;
    let mut notified = None;
    // The second row is new and cannot be kept. The first row commits.
    let failed = transfer::apply_tracked(
        &db,
        &plan,
        &[Action::Insert, Action::Keep],
        &transfer::Selections::new(),
        &cancel,
        |_| {},
        |batch| notified = Some(batch),
    );
    assert!(failed.is_err());
    let pending = PendingIndex::read(&db)?;
    let batch = notified.ok_or("missing notification")?;
    assert_eq!(pending.batches().collect::<Vec<_>>(), [batch]);
    let store = SqliteStore::open_existing(&db)?;
    let changed = store.import_page(batch, -1)?;
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].0, 0);
    let second = transfer::apply(
        &db,
        &preview(&db, &file)?,
        &[Action::Keep, Action::Insert],
        &cancel,
        |_| {},
    )?;
    pending.acknowledge()?;
    pending.acknowledge()?;
    let newer = PendingIndex::read(&db)?;
    assert_eq!(newer.batches().collect::<Vec<_>>(), [second.batch]);
    newer.acknowledge()?;
    assert_eq!(PendingIndex::read(&db)?.batches().count(), 0);
    Ok(())
}

#[test]
fn acknowledgment_does_not_clear_a_later_row_of_an_active_batch() -> TestResult {
    use transfer::PendingIndex;
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let file = tmp.path().join("input.ris");
    SqliteStore::open(&db)?;
    fs::write(&file, ITEMS)?;
    let early = std::cell::OnceCell::new();
    let full = transfer::apply(
        &db,
        &preview(&db, &file)?,
        &[Action::Insert; 2],
        &AtomicBool::new(false),
        |n| {
            if n == 1 {
                let _ = early.set(PendingIndex::read(&db));
            }
        },
    )?;
    let snapshot = early.into_inner().ok_or("first row")??;
    assert_eq!(snapshot.batches().count(), 1);
    snapshot.acknowledge()?;
    let latest = PendingIndex::read(&db)?;
    assert_eq!(latest.batches().collect::<Vec<_>>(), [full.batch]);
    latest.acknowledge()?;
    assert_eq!(PendingIndex::read(&db)?.batches().count(), 0);
    Ok(())
}

#[test]
fn cancel_before_confirmation_does_not_parse_or_publish() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let file = tmp.path().join("input.ris");
    SqliteStore::open(&db)?;
    fs::write(&file, ITEMS)?;
    let plan = preview(&db, &file)?;
    fs::remove_file(&file)?;
    let mut notified = false;
    let result = transfer::apply_tracked(
        &db,
        &plan,
        &[Action::Insert; 2],
        &transfer::Selections::new(),
        &AtomicBool::new(true),
        |_| {},
        |_| notified = true,
    );
    assert!(matches!(result, Err(StorageError::ImportCancelled)));
    assert!(!notified);
    assert!(transfer::history(&db)?.is_empty());
    assert_eq!(transfer::PendingIndex::read(&db)?.batches().len(), 0);
    Ok(())
}

#[test]
#[ignore = "weekly synthetic import, interruption and index verification"]
fn perf_resume_large_import() -> TestResult {
    use reference_application::{SearchFilter, SearchRequest, SearchSort};

    const TOTAL: usize = 1_000;
    const STOP: usize = 317;
    let root = tempfile::tempdir()?;
    let db = root.path().join("library.sqlite3");
    let file = root.path().join("synthetic.xml");
    let rows = (1..=TOTAL)
        .map(|n| format!("<record><ref-type>17</ref-type><title>Example {n:04}</title><rec-number>{n}</rec-number></record>"))
        .collect::<String>();
    fs::write(&file, format!("<records>{rows}</records>"))?;
    SqliteStore::open(&db)?;
    let prepare = || {
        transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::EndNoteXml),
            "synthetic",
            None,
        )
    };
    let mut actions = vec![Action::Insert; TOTAL];
    let cancel = AtomicBool::new(false);
    let first = transfer::apply(&db, &prepare()?, &actions, &cancel, |n| {
        if n == STOP {
            cancel.store(true, Ordering::Relaxed);
        }
    })?;
    assert_eq!((first.added, first.pending), (STOP, TOTAL - STOP));
    let query = SearchRequest {
        generation: 1,
        sort: SearchSort::Registration,
        offset: 0,
        limit: 50,
        filter: SearchFilter::TitleContains("example"),
    };
    let snapshot = Library::new(SqliteStore::open(&db)?).search(query)?;
    assert_eq!(snapshot.total, STOP as u64);
    let started = std::time::Instant::now();
    let plan = prepare()?;
    assert_eq!(plan.rows.len(), TOTAL);
    assert!(
        plan.rows[..STOP]
            .iter()
            .all(|r| r.status == Status::Existing)
    );
    assert!(plan.rows[STOP..].iter().all(|r| r.status == Status::New));
    actions[..STOP].fill(Action::Keep);
    let resumed = transfer::apply(&db, &plan, &actions, &AtomicBool::new(false), |_| {})?;
    assert_eq!(
        (resumed.added, resumed.matched, resumed.pending),
        (TOTAL - STOP, STOP, 0)
    );
    let mut library = Library::new(SqliteStore::open(&db)?);
    let records = library.list()?;
    assert_eq!(records.len(), TOTAL);
    for (i, chunk) in records.chunks(50).enumerate() {
        let page = library.search(SearchRequest {
            offset: u32::try_from(i * 50)?,
            ..query
        })?;
        assert_eq!(page.total, TOTAL as u64);
        assert_eq!(page.records, chunk);
    }
    println!(
        "\nPERF_S01 {{\"committed\":{STOP},\"rows\":{TOTAL},\"resume_ms\":{}}}",
        started.elapsed().as_secs_f64() * 1e3
    );
    Ok(())
}

#[path = "../../../tests/fixtures/interruption.rs"]
mod interruption;

#[test]
fn process_exit_after_first_import_commit_rechecks_a_new_match_on_resume() -> TestResult {
    use transfer::PendingIndex;

    let cancel = AtomicBool::new(false);
    if interruption::child() {
        let db = Path::new("library");
        SqliteStore::open(db)?;
        transfer::apply_tracked(
            db,
            &preview(db, Path::new("input.ris"))?,
            &[Action::Insert; 2],
            &transfer::Selections::new(),
            &cancel,
            |_| {},
            |_| interruption::stop_at("row"),
        )?;
        return Err("import finished".into());
    }

    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let file = dir.path().join("input.ris");
    fs::write(&file, ITEMS)?;
    interruption::interrupt(dir.path(), "row")?;
    let stopped = transfer::history(&db)?.remove(0);
    assert!(stopped.stopped);
    assert_eq!((stopped.added, stopped.pending), (1, 1));
    let library = Library::new(SqliteStore::open_existing(&db)?);
    let first = library.list()?.remove(0);
    assert_eq!(first.bibliography.title, "Study one");
    let pending = PendingIndex::read(&db)?;
    assert_eq!(pending.batches().collect::<Vec<_>>(), [stopped.batch]);
    let retry = preview(&db, &file)?.resume(stopped.batch)?;
    assert_eq!(retry.rows.len(), 1);
    assert_eq!(retry.rows[0].status, Status::New);

    let mut other = Library::new(SqliteStore::open_existing(&db)?);
    let mut edited = first.bibliography.clone();
    edited.title = "Independent correction".into();
    other.edit(&first, &edited)?;
    let second = other.register("local", &retry.rows[0].record.work)?;
    assert!(
        transfer::apply(&db, &retry, &[Action::Insert], &cancel, |_| {})
            .is_err_and(|e| e.is_stale_import())
    );
    assert_eq!(transfer::history(&db)?.len(), 1);
    let fresh = preview(&db, &file)?.resume(stopped.batch)?;
    assert_eq!(fresh.rows[0].existing.as_ref().map(|r| r.id), Some(second));
    let done = transfer::apply(&db, &fresh, &[Action::Keep], &cancel, |_| {})?;
    assert_eq!((done.added, done.matched, done.pending), (0, 1, 0));
    let records = library.list()?;
    assert_eq!(records.len(), 2);
    assert!(
        records
            .iter()
            .any(|r| r.id == first.id && r.bibliography == edited)
    );
    assert!(preview(&db, &file)?.resume(done.batch).is_err());
    Ok(())
}

#[test]
fn process_exit_before_index_acknowledgement_replays_only_pending_imports() -> TestResult {
    use reference_storage::vectors::Cache;
    use transfer::PendingIndex;

    // Use deterministic vectors to isolate the two durable commits from
    // inference. Restart after either commit must converge on the same cache.
    let index = |db: &Path| -> TestResult {
        let store = SqliteStore::open_existing(db)?;
        let pending = PendingIndex::read(db)?;
        let mut cache = Cache::open(db)?;
        let ticket = cache.begin_update()?;
        for batch in pending.batches() {
            for (_, id) in store.import_page(batch, -1)? {
                let work = SqliteStore::read_selection(db, &[id])?.remove(0);
                cache.put(
                    "model",
                    &id.0.to_string(),
                    &work.bibliography.title,
                    &[1., 0.],
                )?;
            }
        }
        interruption::stop_at("vectors");
        cache.end_update(&ticket, None)?;
        interruption::stop_at("acknowledgement");
        pending.acknowledge()?;
        Ok(())
    };
    if interruption::child() {
        return index(Path::new("library"));
    }
    for site in ["vectors", "acknowledgement"] {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library");
        let file = dir.path().join("input.ris");
        fs::write(&file, ITEMS)?;
        let store = SqliteStore::open(&db)?;
        Cache::open(&db)?.activate("model", "profile", &[])?;
        let batch = transfer::apply(
            &db,
            &preview(&db, &file)?,
            &[Action::Insert; 2],
            &AtomicBool::new(false),
            |_| {},
        )?
        .batch;
        interruption::interrupt(dir.path(), site)?;
        let verify = || -> TestResult {
            let cache = Cache::open(&db)?;
            let (_, revision) = Cache::review(&db)?;
            assert_eq!(Cache::usage(&db, &revision)?.active, 2);
            let rows = store.import_page(batch, -1)?;
            assert_eq!(rows.len(), 2);
            for ((_, id), title) in rows.iter().zip(["Study one", "Study two"]) {
                assert_eq!(
                    cache.get("model", &id.0.to_string(), title, 2)?,
                    Some(vec![1., 0.])
                );
            }
            Ok(())
        };
        verify()?;
        assert_eq!(Cache::open(&db)?.needs_update()?, site == "vectors");
        assert_eq!(
            PendingIndex::read(&db)?.batches().collect::<Vec<_>>(),
            [batch]
        );
        index(&db)?;
        verify()?;
        assert!(!Cache::open(&db)?.needs_update()?);
        assert_eq!(PendingIndex::read(&db)?.batches().len(), 0);
    }
    Ok(())
}
