use std::{fs, sync::atomic::AtomicBool};

use reference_application::{ReferenceStore, TrashStore};
use reference_domain::CitationKey;
use reference_import::Format;
use reference_storage::{
    SqliteStore,
    transfer::{self, Action, Field, Selection, Selections, Status},
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn new_rows_with_the_same_title_require_review_if_either_year_is_missing() -> TestResult {
    for (first, second, review) in [
        ("PY  - 2025\n", "", true),
        ("", "PY  - 2025\n", true),
        ("PY  - 2025\n", "PY  - 2024\n", false),
    ] {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let store = SqliteStore::open(&db)?;
        let file = dir.path().join("source.ris");
        fs::write(
            &file,
            format!(
                "TY  - JOUR\nID  - A\nTI  - Study\n{first}ER  -\nTY  - JOUR\nID  - B\nTI  - STUDY\n{second}ER  -\n"
            ),
        )?;
        let plan = transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            "study",
            None,
        )?;
        assert_eq!(plan.rows[0].status, Status::New);
        let (status, action) = if review {
            (Status::Ambiguous, Action::Skip)
        } else {
            (Status::New, Action::Insert)
        };
        assert_eq!(plan.rows[1].status, status);
        transfer::apply(
            &db,
            &plan,
            &[Action::Insert, action],
            &AtomicBool::new(false),
            |_| {},
        )?;
        assert_eq!(store.list()?.len(), if review { 1 } else { 2 });
    }
    Ok(())
}

fn collision(action: Action, second_year: &str, expected_year: i32) -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let file = dir.path().join("source.ris");
    let preview = || {
        transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            "study",
            None,
        )
    };
    let cancel = AtomicBool::new(false);
    fs::write(&file, "TY  - JOUR\nID  - A\nTI  - Old\nPY  - 2022\nER  -\n")?;
    transfer::apply(&db, &preview()?, &[Action::Insert], &cancel, |_| {})?;
    let original = store.list()?.remove(0);
    fs::write(
        &file,
        format!(
            "TY  - JOUR\nID  - A\nTI  - New\nPY  - 2021\nER  -\nTY  - JOUR\nID  - B\nTI  - New\n{second_year}ER  -\n"
        ),
    )?;
    let plan = preview()?;
    assert_eq!(plan.rows[0].status, Status::Changed);
    assert_eq!(plan.rows[1].status, Status::New);
    let mut selections = Selections::new();
    if action == Action::Reconcile {
        selections.insert(0, Selection::from([Field::Title]));
    }
    let result = transfer::apply_with_fields(
        &db,
        &plan,
        &[action, Action::Insert],
        &selections,
        &cancel,
        |_| {},
    );
    assert!(result.is_err_and(|e| e.is_stale_import()));
    let saved = store.list()?;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].id, original.id);
    assert_eq!(saved[0].bibliography.title, "New");
    assert_eq!(saved[0].bibliography.year, Some(expected_year));
    let log = &transfer::history(&db)?[0];
    assert_eq!((log.updated, log.pending, log.added), (1, 1, 0));
    let next = preview()?;
    assert_eq!(next.rows[0].status, Status::Existing);
    assert_eq!(
        next.rows[1].existing.as_ref().map(|r| r.id),
        Some(original.id)
    );
    assert_eq!(
        next.rows[1].status,
        if action == Action::Reconcile {
            Status::Existing
        } else {
            Status::Ambiguous
        }
    );
    Ok(())
}

#[test]
fn adopting_only_the_title_can_create_a_match_with_a_later_year() -> TestResult {
    collision(Action::Reconcile, "PY  - 2022\n", 2022)
}

#[test]
fn full_update_can_create_a_match_with_a_later_undated_record() -> TestResult {
    collision(Action::Update, "", 2021)
}

#[test]
fn import_requires_the_reviewed_library_even_for_an_identical_copy() -> TestResult {
    for duplicate in [false, true] {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let file = dir.path().join("source.ris");
        fs::write(&file, "TY  - JOUR\nTI  - Study\nL1  - abc.pdf\nER  -\n")?;
        fs::write(dir.path().join("abc.pdf"), b"%PDF-1.5 study")?;
        drop(SqliteStore::open(&db)?);
        let plan = transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            "study",
            Some(dir.path()),
        )?;
        plan.check_destination(&db)?;
        let prior = dir.path().join("original");
        fs::rename(&db, &prior)?;
        if duplicate {
            fs::copy(&prior, &db)?;
        } else {
            drop(SqliteStore::open(&db)?);
        }
        let before = fs::read(&db)?;
        assert!(
            plan.check_destination(&db)
                .is_err_and(|e| e.is_stale_import())
        );
        let result = transfer::apply(
            &db,
            &plan,
            &[Action::Insert],
            &AtomicBool::new(false),
            |_| {},
        );
        assert!(result.is_err_and(|e| e.is_stale_import()));
        assert_eq!(fs::read(&db)?, before);
        assert!(transfer::history(&db)?.is_empty());
        assert!(SqliteStore::open_existing(&db)?.list()?.is_empty());
        assert!(!dir.path().join("library.sqlite3.files").exists());
    }
    Ok(())
}

#[test]
fn same_rows_after_a_lineage_change_do_not_authorize_an_update() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let file = dir.path().join("study.ris");
    let store = SqliteStore::open(&db)?;
    let preview = || {
        transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            "study",
            None,
        )
    };
    let cancel = AtomicBool::new(false);
    fs::write(&file, "TY  - JOUR\nID  - A\nTI  - Old\nER  -\n")?;
    transfer::apply(&db, &preview()?, &[Action::Insert], &cancel, |_| {})?;
    fs::write(&file, "TY  - JOUR\nID  - A\nTI  - New\nER  -\n")?;
    let plan = preview()?;
    let other = rusqlite::Connection::open(&db)?;
    other.execute(
        "UPDATE scrinium_backup_lineage SET token=randomblob(16)",
        [],
    )?;
    let result = transfer::apply(&db, &plan, &[Action::Update], &cancel, |_| {});
    assert!(result.is_err_and(|e| e.is_stale_import()));
    assert_eq!(store.list()?[0].bibliography.title, "Old");
    assert_eq!(transfer::history(&db)?.len(), 1);
    let current = preview()?;
    other.execute("INSERT INTO labels(kind,name) VALUES ('tag','extra')", [])?;
    transfer::apply(&db, &current, &[Action::Update], &cancel, |_| {})?;
    assert_eq!(store.list()?[0].bibliography.title, "New");
    Ok(())
}

#[test]
fn preview_never_enrolls_an_unidentified_legacy_database() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let file = dir.path().join("source.ris");
    drop(SqliteStore::open(&db)?);
    fs::write(&file, "TY  - JOUR\nTI  - Article\nER  -\n")?;
    rusqlite::Connection::open(&db)?.execute("DROP TABLE scrinium_backup_lineage", [])?;
    let before = fs::read(&db)?;
    let preview = || {
        transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            "test",
            None,
        )
    };
    assert!(preview().is_err_and(|e| e.is_stale_import()));
    assert_eq!(fs::read(&db)?, before);
    drop(SqliteStore::open_existing(&db)?);
    assert_eq!(preview()?.rows.len(), 1);
    Ok(())
}

#[test]
fn changed_identity_between_rows_leaves_the_rest_pending() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let file = dir.path().join("source.ris");
    let store = SqliteStore::open(&db)?;
    fs::write(
        &file,
        "TY  - JOUR\nTI  - A\nER  -\nTY  - JOUR\nTI  - B\nER  -\n",
    )?;
    let plan = transfer::preview(
        &db,
        &file,
        reference_import::parser(Format::Ris),
        "test",
        None,
    )?;
    let other = rusqlite::Connection::open(&db)?;
    let result = transfer::apply(
        &db,
        &plan,
        &[Action::Insert; 2],
        &AtomicBool::new(false),
        |n| {
            if n == 1 {
                assert!(
                    other
                        .execute(
                            "UPDATE scrinium_backup_lineage SET token=randomblob(16)",
                            []
                        )
                        .is_ok()
                );
            }
        },
    );
    assert!(result.is_err_and(|e| e.is_stale_import()));
    assert_eq!(store.list()?.len(), 1);
    assert_eq!(transfer::history(&db)?[0].pending, 1);
    assert!(plan.resume(1).is_err_and(|e| e.is_stale_import()));
    Ok(())
}

#[test]
fn illegal_last_decision_preserves_the_durable_prefix_for_recovery() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let file = dir.path().join("source.ris");
    fs::write(
        &file,
        "TY  - JOUR\nTI  - First\nER  -\nTY  - JOUR\nTI  - Last\nER  -\n",
    )?;
    let plan = transfer::preview(
        &db,
        &file,
        reference_import::parser(Format::Ris),
        "study",
        None,
    )?;
    let actions = [Action::Insert, Action::Update];
    assert!(
        transfer::apply(&db, &plan, &actions, &AtomicBool::new(false), |_| {})
            .is_err_and(|error| error.is_stale_import())
    );
    let saved = store.list()?;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].bibliography.title, "First");
    let history = transfer::history(&db)?;
    assert_eq!((history[0].added, history[0].pending), (1, 1));
    Ok(())
}

#[test]
fn ris_classification_is_independent_of_insertion_order() -> TestResult {
    let mut results = Vec::new();
    for first_trashed in [true, false] {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("in.ris");
        let path = dir.path().join("db");
        fs::write(&file, "TY  - JOUR\nTI  - Same title\nPY  - 2024\nER  -\n")?;
        let mut work = reference_application::transfer::ImportedRecord::new(
            "sample",
            reference_domain::ReferenceKind::JournalArticle,
        )
        .work;
        work.title = "Same title".into();
        work.year = Some(2024);
        let mut store = SqliteStore::open(&path)?;
        for first in [true, false] {
            let to_trash = first == first_trashed;
            let key = CitationKey::new(if to_trash { "trash" } else { "live" }).ok_or("key")?;
            let id = store.insert(&key, &work)?.ok_or("reference")?;
            if to_trash {
                store.move_to_trash(&[id])?
            }
        }
        let p = transfer::preview(
            &path,
            &file,
            reference_import::parser(reference_import::Format::Ris),
            "test",
            None,
        )?;
        results.push(p.rows[0].status);
    }
    assert_eq!(results, [Status::Ambiguous; 2]);
    Ok(())
}
