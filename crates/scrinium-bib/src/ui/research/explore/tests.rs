use super::*;
use reference_domain::analysis::{Point, connections};

#[test]
fn a_priority_export_cannot_rank_an_undecided_hold_or_inject_a_formula() {
    let points = [
        Point {
            priority: Some(0.02),
            ..Default::default()
        },
        Point {
            priority: None,
            ..Default::default()
        },
        Point {
            priority: Some(0.83),
            ..Default::default()
        },
    ];
    assert_eq!(priority(&points), vec![2, 0]);
    assert_eq!(safe("=value\tx\ny"), "'=value x y");
    assert_eq!(safe(" +1"), "' +1");
}

#[test]
fn hidden_fields_and_targets_outside_the_scope_do_not_create_links()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("project");
    crate::ui::document_samples::seed(&path)?;
    let ids: Vec<_> = crate::services::research::test_records(&path)?
        .iter()
        .filter_map(|p| ReportId::of(&p.citation_key))
        .collect();
    let spec = ProjectSpec::new("Test", "").ok_or("spec")?;
    let b = execute(
        &path,
        None,
        Operation::Create(spec, STARTERS[0].definitions(), ids),
    )?
    .book
    .ok_or("book")?;
    let project = Some(b.project.id);
    let mut spec = b.fields[0].spec.clone();
    spec.kind = FieldKind::Reference;
    let b = execute(
        &path,
        project,
        Operation::Field(Some(b.fields[0].clone()), spec.clone()),
    )?
    .book
    .ok_or("field")?;
    let edit = Edit::new(&b.rows[0], &b.fields[0], &b);
    let link = Cell::Value(b.rows[1].latest.report.citation_id());
    let b = execute(&path, project, Operation::Cell(edit.request(), link, None))?
        .book
        .ok_or("link")?;
    assert_eq!(connections(&b, &b.rows).len(), 1);
    assert!(connections(&b, &b.rows[..1]).is_empty());
    spec.hidden = true;
    let b = execute(
        &path,
        project,
        Operation::Field(Some(b.fields[0].clone()), spec),
    )?
    .book
    .ok_or("hidden")?;
    assert!(connections(&b, &b.rows).is_empty());
    Ok(())
}

#[test]
fn theme_candidates_skip_missing_and_already_annotated_cells() {
    assert!(eligible(None));
    assert!(!eligible(Some(&Cell::Value("edited".into()))));
    assert!(!eligible(Some(&Cell::Missing)));
    assert!(!eligible(Some(&Cell::NotApplicable)));
}

#[test]
fn saving_a_quick_analysis_keeps_the_scope_without_changing_its_origin() {
    let mut table = ViewSpec::new("Team A", ViewKind::Table);
    table.filter = "intervention".into();
    table.sort.push((Column::Year, true));
    for (kind, _) in VIEWS {
        let draft = draft_analysis(Some(&table), kind);
        assert!(draft.name.is_empty());
        assert_eq!(draft.kind, kind);
        assert_eq!(draft.filter, table.filter);
        assert_eq!(draft.sort, table.sort);
        assert_eq!(draft.columns, table.columns);
    }
    assert_eq!(table.kind, ViewKind::Table);
    assert_eq!(table.name, "Team A");
}

#[test]
fn model_switch_only_offers_an_actual_alternative() {
    assert_eq!(switch_label(&Space::Lexical, false), None);
    assert_eq!(switch_label(&Space::Incomplete, false), None);
    assert_eq!(switch_label(&Space::Lexical, true), Some("atlas-auto"));
    assert_eq!(
        switch_label(&Space::Model("E5".into()), false),
        Some("atlas-lexical")
    );
}
