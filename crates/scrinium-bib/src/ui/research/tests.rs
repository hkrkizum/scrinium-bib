use super::*;
use reference_application::ReferenceStore;

type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn checked_selection_wins_without_implicitly_enrolling_the_preview() {
    let a = ReferenceId(1);
    let b = ReferenceId(2);
    assert_eq!(selection(false, &[a], Some(b)), vec![a]);
    assert_eq!(selection(false, &[], Some(b)), vec![b]);
    assert!(selection(true, &[a], Some(b)).is_empty());
}

#[test]
fn every_starter_creates_editable_fields_and_three_distinct_persisted_views() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("research");
    crate::ui::document_samples::seed(&path)?;
    let id = SqliteStore::open_existing(&path)?.list()?[0].id;
    let chosen = data::candidates(&path, &[id])?;
    let selected = vec![chosen[0].0];
    assert_eq!(STARTERS.len(), 7);
    for (i, starter) in STARTERS.iter().enumerate() {
        let spec = ProjectSpec::new(&format!("P{i}"), starter.name).ok_or("spec")?;
        let result = execute(&path, None, Operation::Create(spec, i, selected.clone()))?;
        let book = result.book.ok_or("book")?;
        assert_eq!(book.rows.len(), 1);
        assert!(book.fields.len() >= 3);
        for kind in [ViewKind::Table, ViewKind::Board, ViewKind::Matrix] {
            assert!(book.views.iter().any(|v| v.spec.kind == kind));
        }
        let latest = book.rows[0].latest.clone();
        let assessed = Assessment::new(Decision::Exclude, "Other cohort").ok_or("reason")?;
        let result = execute(
            &path,
            Some(book.project.id),
            Operation::Screen(latest.clone(), assessed),
        )?;
        assert_ne!(result.book.ok_or("reload")?.rows[0].latest, latest);
        assert!(execute(&path, Some(book.project.id), Operation::Remove(latest)).is_err());
    }
    Ok(())
}
