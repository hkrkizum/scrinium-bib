use std::{fs, sync::atomic::AtomicBool};

use reference_application::ReferenceStore;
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
        let plan = transfer::preview(&db, &file, Format::Ris, "study", None)?;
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
    let preview = || transfer::preview(&db, &file, Format::Ris, "study", None);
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
