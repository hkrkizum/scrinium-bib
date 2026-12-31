use super::*;
use reference_application::ReferenceStore;
type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn worksheet_ui_edits_same_cell_across_three_views_and_rejects_stale_edits() -> Test {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("active");
    crate::ui::document_samples::seed(&path)?;
    let ids: Vec<_> = SqliteStore::open_existing(&path)?
        .list()?
        .iter()
        .map(|r| r.id)
        .collect();
    let chosen = data::candidates(&path, &ids)?;
    let reports = chosen.iter().map(|c| c.0).collect();
    let project = ProjectSpec::new("Sample", "Check").ok_or("project")?;
    let book = execute(&path, None, Operation::Create(project, 4, reports))?
        .book
        .ok_or("new")?;
    let id = Some(book.project.id);
    let n = book
        .fields
        .iter()
        .find(|f| f.spec.name == t("sample"))
        .ok_or("sample")?;
    let row = &book.rows[0];
    let apply = |raw: &str| {
        Operation::Cell(
            Box::new(Edit::new(row, n, Cell::Empty)),
            Cell::Value(raw.into()),
        )
    };
    let fresh = execute(&path, id, apply("120"))?.book.ok_or("sample")?;
    assert!(execute(&path, id, apply("90")).is_err());
    for v in &fresh.views {
        let mut layout = v.spec.clone();
        layout.filter = "120".into();
        let rows = fresh.visible(&layout);
        layout.filter = t("empty").into();
        assert_eq!(fresh.visible(&layout).len(), fresh.rows.len());
        layout.filter = t("unreviewed").into();
        assert_eq!(fresh.visible(&layout).len(), fresh.rows.len());
        assert_eq!(rows.len(), 1);
        assert_eq!(fresh.value(&rows[0], Column::Field(n.id)), "120");
    }
    let mut revised = n.spec.clone();
    revised.kind = FieldKind::Date;
    assert_eq!(fresh.incompatible(n.id, &revised), ["120"]);
    let table = fresh.views.first().ok_or("starter table")?;
    let mut draft = table.spec.clone();
    let size = Column::Field(n.id);
    change(&mut draft, size, Change::Earlier);
    change(&mut draft, size, Change::Wider);
    change(&mut draft, size, Change::Sort);
    change(&mut draft, Column::Year, Change::Sort);
    change(&mut draft, size, Change::Sort);
    change(&mut draft, Column::Decision, Change::Group);
    assert_eq!(draft.sort, [(size, true), (Column::Year, false)]);
    assert_eq!(draft.group, Some(Column::Decision));
    assert_eq!(draft.columns[5], (size, 194));
    let save = Operation::SaveView(Some(table.clone()), draft.clone());
    execute(&path, id, save)?;
    let restored = execute(&path, id, Operation::Select)?.book.ok_or("views")?;
    assert_eq!(restored.views[0].spec, draft);
    let kept = execute(&path, id, Operation::DeleteView(restored.views[0].clone()))?
        .book
        .ok_or("remaining")?;
    assert_eq!(kept.views.len(), 2);
    assert_eq!(kept.value(row, size), "120");
    Ok(())
}

#[test]
fn title_cannot_be_hidden_and_choices_are_not_split_inside_words() {
    let mut draft = ViewSpec::new("Test", ViewKind::Table);
    change(&mut draft, Column::Title, Change::Visible);
    assert_eq!(draft.columns[0].0, Column::Title);
    assert_eq!(toggle("New York, London", "York"), "New York, London, York");
    assert_eq!(toggle("New York, London", "New York"), "London");
}
