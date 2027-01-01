use reference_application::ReferenceStore;
use reference_domain::ReferenceId;
use reference_import::Format;
use reference_storage::{
    SqliteStore,
    duplicates::Undo,
    transfer::{self, Action, Field, Preview, Selections},
};
use std::{collections::BTreeSet, fs, path::Path, sync::atomic::AtomicBool};
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn preview(root: &Path, id: &str, title: &str, doi: &str) -> TestResult<Preview> {
    let file = root.join("works.ris");
    fs::write(
        &file,
        format!("TY  - JOUR\nID  - {id}\nTI  - {title}\nDO  - {doi}\nER  -\n"),
    )?;
    Ok(transfer::preview(
        &root.join("db"),
        &file,
        reference_import::parser(Format::Ris),
        "test",
        None,
    )?)
}

fn merged(root: &Path) -> TestResult<(SqliteStore, Undo)> {
    let db = root.join("db");
    let mut store = SqliteStore::open(&db)?;
    for (id, title, action) in [
        ("A", "Alpha", Action::Insert),
        ("B", "Beta", Action::Separate),
    ] {
        let plan = preview(root, id, title, "10.1234/demo")?;
        transfer::apply(&db, &plan, &[action], &AtomicBool::new(false), |_| {})?;
    }
    let pair = store
        .duplicate_scan()?
        .next_pair(&mut store, &BTreeSet::new())?
        .ok_or("missing pair")?;
    let receipt = store.merge_duplicate(&pair, ReferenceId(1))?;
    Ok((store, receipt))
}

fn select_title() -> Selections {
    Selections::from([(0, BTreeSet::from([Field::Title]))])
}

#[test]
fn merged_import_can_only_modify_explicitly_approved_fields_of_the_reviewed_survivor() -> TestResult
{
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("db");
    let (mut store, undo) = merged(dir.path())?;
    let replay = preview(dir.path(), "B", "Corrected", "10.1234/demo")?;
    let row = &replay.rows[0];
    assert_eq!(row.existing.as_ref().ok_or("target")?.id, ReferenceId(1));
    for denied in [Action::Update, Action::Insert, Action::Keep] {
        assert!(transfer::apply(&db, &replay, &[denied], &AtomicBool::new(false), |_| {}).is_err());
    }
    assert_eq!(store.list()?[0].bibliography.title, "Alpha");
    let summary = transfer::apply_with_fields(
        &db,
        &replay,
        &[Action::Reconcile],
        &select_title(),
        &AtomicBool::new(false),
        |_| {},
    )?;
    assert_eq!(summary.updated, 1);
    assert_eq!(store.list()?[0].bibliography.title, "Corrected");
    assert!(store.undo_duplicate_merge(&undo).is_err());
    let again = preview(dir.path(), "B", "Further correction", "10.1234/demo")?;
    assert_eq!(
        again.rows[0].existing.as_ref().ok_or("target")?.id,
        ReferenceId(1)
    );
    assert_eq!(store.list()?.len(), 1);
    Ok(())
}

#[test]
fn merged_replay_never_uses_doi_alone_and_undo_invalidates_pending_decisions() -> TestResult {
    let dir = tempfile::tempdir()?;
    let (mut store, undo) = merged(dir.path())?;
    for (id, doi) in [("C", "10.1234/demo"), ("B", "10.1234/different")] {
        let plan = preview(dir.path(), id, "Changed", doi)?;
        assert!(plan.rows[0].changes(&Default::default()).is_empty());
    }
    let plan = preview(dir.path(), "B", "Changed", "10.1234/demo")?;
    assert!(!plan.rows[0].changes(&Default::default()).is_empty());
    store.undo_duplicate_merge(&undo)?;
    let stale = transfer::apply_with_fields(
        &dir.path().join("db"),
        &plan,
        &[Action::Reconcile],
        &select_title(),
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(stale.is_err());
    assert_eq!(store.list()?.len(), 2);
    Ok(())
}

#[test]
fn corrected_survivor_distinguishes_its_donor_from_other_competing_hits() -> TestResult {
    let dir = tempfile::tempdir()?;
    let (mut store, _) = merged(dir.path())?;
    let correction = || preview(dir.path(), "A", "Changed", "10.1234/demo");
    let plan = correction()?;
    assert_eq!(plan.rows[0].status, transfer::Status::Changed);
    let key = reference_domain::CitationKey::new("third").ok_or("bad key")?;
    store.insert(&key, &plan.rows[0].record.work)?;
    assert_eq!(correction()?.rows[0].status, transfer::Status::Ambiguous);
    let donor = preview(dir.path(), "B", "Changed", "10.1234/demo")?;
    assert!(donor.rows[0].changes(&Default::default()).is_empty());
    Ok(())
}

#[test]
fn explicit_separation_never_reuses_the_donor_key_or_modifies_the_survivor() -> TestResult {
    let dir = tempfile::tempdir()?;
    let (store, _) = merged(dir.path())?;
    let plan = preview(dir.path(), "B", "Different paper", "10.1234/other")?;
    let row = &plan.rows[0];
    assert!(row.merged_from().is_some_and(|old| old != row.key));
    let result = transfer::apply(
        &dir.path().join("db"),
        &plan,
        &[Action::Separate],
        &AtomicBool::new(false),
        |_| {},
    )?;
    assert_eq!(result.added, 1);
    let list = store.list()?;
    assert_eq!(list[0].bibliography.title, "Alpha");
    assert_eq!(list[1].bibliography.title, "Different paper");
    Ok(())
}
