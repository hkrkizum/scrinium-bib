use super::*;
use reference_application::ReferenceStore;
use reference_domain::review::{Batch, Record, SearchSpec};

type Test = Result<(), Box<dyn std::error::Error>>;

fn book(path: &std::path::Path) -> Result<Book, Box<dyn std::error::Error>> {
    crate::ui::document_samples::seed(path)?;
    let ids: Vec<_> = SqliteStore::open_existing(path)?
        .list()?
        .iter()
        .map(|r| r.id)
        .collect();
    let project = ProjectSpec::new("Rehabilitation", "Review").ok_or("spec")?;
    let reports = data::candidates(path, &ids)?
        .into_iter()
        .map(|v| v.0)
        .collect();
    Ok(execute(path, None, Operation::Create(project, 3, reports))?
        .book
        .ok_or("create")?)
}

#[test]
fn at02_dashboard_reopens_the_same_value_as_matrix_and_restores_layout() -> Test {
    let files = tempfile::tempdir()?;
    let path = files.path().join("dashboard");
    let before = book(&path)?;
    let id = Some(before.project.id);
    let field = before
        .fields
        .iter()
        .find(|f| f.spec.name == t("sample"))
        .ok_or("n")?;
    let col = Column::Field(field.id);
    let row = &before.rows[0];
    let edit = Edit::new(row, field, Cell::Empty);
    execute(
        &path,
        id,
        Operation::Cell(Box::new(edit), Cell::Value("120".into())),
    )?;
    let mut layout = ViewSpec::new("Enrolled", ViewKind::Dashboard);
    layout.columns.insert(0, (col, 212));
    layout.filter = "120".into();
    layout.group = Some(col);
    execute(&path, id, Operation::SaveView(None, layout.clone()))?;
    let book = execute(&path, id, Operation::Select)?.book.ok_or("read")?;
    let saved = &book
        .views
        .iter()
        .find(|v| v.spec.kind == ViewKind::Dashboard)
        .ok_or("view")?
        .spec;
    assert_eq!(*saved, layout);
    let rows = book.visible(saved);
    let dashboard = Dashboard::distribution(&book, &rows, saved, None);
    assert_eq!(dashboard.column, Some(col));
    let group = dashboard
        .lines
        .iter()
        .find(|l| l.item == "120")
        .ok_or("bucket")?;
    assert_eq!(group.reports, [row.latest.report]);
    let matrix = book
        .views
        .iter()
        .find(|v| v.spec.kind == ViewKind::Matrix)
        .ok_or("matrix")?;
    let matrix_rows = book.visible(&matrix.spec);
    let same = matrix_rows
        .iter()
        .find(|r| r.latest.report == group.reports[0])
        .ok_or("drilldown")?;
    assert_eq!(book.value(same, col), group.item);
    assert_eq!(
        Dashboard::prisma(&book)
            .lines
            .iter()
            .find(|l| l.label == t("dash-screened"))
            .ok_or("all")?
            .reports
            .len(),
        before.rows.len()
    );
    Ok(())
}

#[test]
fn every_occurrence_is_traceable_to_its_source_and_exclusions_keep_reasons() -> Test {
    let files = tempfile::tempdir()?;
    let mut book = book(&files.path().join("trace"))?;
    book.rows.truncate(1);
    let latest = &mut book.rows[0].latest;
    let report = latest.report;
    latest.action =
        ResearchAction::Screened(Assessment::new(Decision::Exclude, "Cohort").ok_or("reason")?);
    for id in 1..=2 {
        book.review.batches.push(Batch {
            id,
            recorded_at: id,
            spec: SearchSpec {
                source: format!("Source {id}"),
                duplicate_reason: "Matched ID".into(),
                date: "2026-10-04".into(),
                ..Default::default()
            },
            records: vec![Record {
                report,
                duplicate: id == 2,
            }],
        });
    }
    let dashboard = Dashboard::prisma(&book);
    assert!(dashboard.consistent);
    assert_eq!(dashboard.lines[0].reports, [report, report]);
    assert_eq!(dashboard.lines[1].reports, [report]);
    assert_eq!(
        dashboard
            .lines
            .iter()
            .find(|l| l.item == "Cohort")
            .ok_or("reason")?
            .reports,
        [report]
    );
    let sources = record_notes(&book, false, 0);
    assert!(sources[0].contains("Source 1"));
    assert!(sources[1].contains("Source 2"));
    assert_eq!(record_notes(&book, true, 0), &sources[1..]);
    Ok(())
}

#[test]
fn later_pages_keep_duplicate_sources_distinct_and_hidden_columns_out_of_the_chart() -> Test {
    let files = tempfile::tempdir()?;
    let mut book = book(&files.path().join("pages"))?;
    let mut layout = ViewSpec::new("Names", ViewKind::Dashboard);
    layout.columns.truncate(1);
    let chart = Dashboard::distribution(&book, &book.rows, &layout, None);
    assert_eq!(chart.column, Some(Column::Title));
    let report = book.rows[0].latest.report;
    for id in 1..=51 {
        book.review.batches.push(Batch {
            id,
            recorded_at: id,
            spec: SearchSpec {
                source: format!("Source {id}"),
                ..Default::default()
            },
            records: vec![Record {
                report,
                duplicate: id > 1,
            }],
        });
    }
    let last = record_notes(&book, true, 2 * PAGE);
    assert_eq!(last.len(), 2);
    assert!(last[0].contains("Source 50"));
    assert!(last[1].contains("Source 51"));
    Ok(())
}
