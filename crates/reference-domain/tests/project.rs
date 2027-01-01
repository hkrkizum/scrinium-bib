//! The project boundary binds identities before evaluating a caller's scope.
use reference_domain::{
    ReferenceId,
    project::{ProjectData, ProjectScope, ResearchSnapshot},
    research::{
        Assessment, Decision, ProjectId, ProjectSpec, ReportId, ResearchAction, ResearchEvent,
        ResearchProject, ResearchRow,
    },
    review::{FullAssessment, FullDecision, FullEvent, Review},
    worksheet::{
        Cell, CellState, Column, Condition, Field, FieldId, FieldKind, FieldSpec, ViewKind,
        ViewSpec,
    },
};

type Test<T = ()> = Result<T, &'static str>;

fn data() -> Test<ProjectData> {
    let id = ProjectId([1; 16]);
    let accepted = Assessment::new(Decision::Include, "").ok_or("screen")?;
    let rows: Vec<_> = (1..=3u8)
        .map(|n| ResearchRow {
            latest: ResearchEvent {
                project: id,
                report: ReportId([n; 16]),
                revision: n.into(),
                recorded_at: 0,
                action: if n == 3 {
                    ResearchAction::Joined
                } else {
                    ResearchAction::Screened(accepted.clone())
                },
            },
            work: ReferenceId(n.into()),
            title: format!("Study {n}"),
            year: None,
        })
        .collect();
    let field = Field {
        project: id,
        id: FieldId(7),
        revision: 1,
        spec: FieldSpec::new("Blinded", FieldKind::Check),
    };
    let first = &rows[0].latest;
    let second = &rows[1].latest;
    let full = |first: i64, report| FullEvent {
        revision: first + 1,
        recorded_at: 0,
        first,
        report,
        value: FullAssessment {
            decision: FullDecision::Include,
            reason: String::new(),
            note: String::new(),
            study: String::new(),
        },
    };
    Ok(ProjectData {
        project: ResearchProject {
            id,
            spec: ProjectSpec::new("Study", "").ok_or("project")?,
        },
        review: Review {
            // A former first-pass decision must not make the second report eligible.
            history: vec![full(first.revision, first.report), full(9, second.report)],
            batches: vec![],
        },
        cells: [
            ((first.report, field.id), Cell::Value("true".into())),
            ((second.report, field.id), Cell::Missing),
        ]
        .into(),
        revisions: [
            ((first.report, field.id), 1),
            ((second.report, field.id), 1),
        ]
        .into(),
        fields: vec![field],
        views: vec![],
        content: rows.iter().map(|r| (r.latest.report, [0; 32])).collect(),
        rows,
    })
}

#[test]
fn reject_foreign_inactive_duplicate_or_mismatched_data() -> Test {
    let valid = data()?;
    let mut other = valid.clone();
    other.rows[0].latest.project = ProjectId([2; 16]);
    assert!(ResearchSnapshot::new(other).is_none());
    let mut removed = valid.clone();
    removed.rows[0].latest.action = ResearchAction::Removed;
    assert!(ResearchSnapshot::new(removed).is_none());
    let mut duplicate = valid.clone();
    duplicate.rows.push(duplicate.rows[0].clone());
    assert!(ResearchSnapshot::new(duplicate).is_none());
    let mut invalid = valid.clone();
    invalid
        .cells
        .insert((ReportId([9; 16]), FieldId(7)), Cell::Missing);
    assert!(ResearchSnapshot::new(invalid).is_none());
    let mut missing = valid.clone();
    missing.revisions.clear();
    assert!(ResearchSnapshot::new(missing).is_none());
    let mut wrong = valid;
    wrong.fields[0].project = ProjectId([3; 16]);
    assert!(ResearchSnapshot::new(wrong).is_none());
    Ok(())
}

#[test]
fn selection_intersects_active_members_and_current_decisions_before_sorting() -> Test {
    let project = ResearchSnapshot::new(data()?).ok_or("snapshot")?;
    let ids = |scope: ProjectScope, requested: Option<&[ReportId]>| {
        project
            .select(scope, requested)
            .into_iter()
            .map(|row| row.latest.report)
            .collect::<Vec<_>>()
    };
    let [a, b, c, outside] = [1, 2, 3, 4].map(|n| ReportId([n; 16]));
    assert_eq!(ids(ProjectScope::All, None), [a, b, c]);
    assert!(ids(ProjectScope::All, Some(&[])).is_empty());
    assert_eq!(ids(ProjectScope::Included, None), [a, b]);
    assert_eq!(ids(ProjectScope::Final, None), [a]);
    assert!(ids(ProjectScope::Final, Some(&[outside, b, c])).is_empty());
    let mut view = ViewSpec::new("Primary", ViewKind::Gallery);
    view.condition = Some(Condition::Decision(Decision::Include));
    view.sort.push((Column::Title, true));
    assert_eq!(
        ids(ProjectScope::Visible(&view), Some(&[a, b, b, c, outside])),
        [b, a]
    );
    assert_eq!(project.flow().screened, [a, b, c]);
    Ok(())
}

#[test]
fn observations_and_substring_filters_have_distinct_semantics() -> Test {
    let mut source = data()?;
    let field = source.fields[0].id;
    let mut spec = ViewSpec::new("Check", ViewKind::Table);
    spec.columns.push((Column::Field(field), 100));
    let matches = |source: &ProjectData, state| {
        let mut spec = spec.clone();
        spec.condition = Some(Condition::Cell(field, state));
        let mut rows = source.rows.clone();
        spec.apply(&mut rows, &source.fields, &source.cells);
        rows.into_iter().map(|r| r.work.0).collect::<Vec<_>>()
    };
    assert_eq!(matches(&source, CellState::Check(true)), [1]);
    assert_eq!(matches(&source, CellState::Missing), [2]);
    assert_eq!(matches(&source, CellState::Empty), [3]);
    source.cells.insert(
        (source.rows[0].latest.report, field),
        Cell::Value("false".into()),
    );
    source
        .cells
        .insert((source.rows[1].latest.report, field), Cell::NotApplicable);
    assert_eq!(matches(&source, CellState::Check(false)), [1]);
    assert_eq!(matches(&source, CellState::NotApplicable), [2]);
    spec.condition = Some(Condition::Unreviewed);
    spec.filter = "study 3".into();
    spec.apply(&mut source.rows, &source.fields, &source.cells);
    assert_eq!(source.rows.len(), 1);
    spec.filter = "unreviewed".into();
    spec.apply(&mut source.rows, &source.fields, &source.cells);
    assert!(source.rows.is_empty());
    Ok(())
}

#[test]
fn a_single_cell_edit_shares_ten_thousand_rows_and_review_events() -> Test {
    use reference_domain::worksheet::Observation;
    let mut source = data()?;
    let template = source.rows.remove(0);
    let event = source.review.history.remove(0);
    source.cells.clear();
    source.revisions.clear();
    source.content.clear();
    source.rows.clear();
    source.review.history.clear();
    for n in 1..=10_000_i64 {
        let mut row = template.clone();
        row.work = ReferenceId(n);
        row.latest.report = ReportId(i128::from(n).to_be_bytes());
        row.title = format!("Study {n}");
        let mut decision = event.clone();
        decision.report = row.latest.report;
        source.review.history.push(decision);
        source.content.insert(row.latest.report, [0; 32]);
        source.rows.push(row);
    }
    let before = ResearchSnapshot::new(source).ok_or("snapshot")?;
    let mut after = before.clone();
    let member = &before.rows[9_999].latest;
    let field = &before.fields[0];
    assert!(after.refresh_observation(
        member,
        field,
        Observation {
            value: Cell::Missing,
            revision: 1,
        }
    ));
    assert!(before.cells.is_empty());
    assert_eq!(
        after.cells.get(&(member.report, field.id)),
        Some(&Cell::Missing)
    );
    assert!(std::ptr::eq(&before.rows, &after.rows));
    assert!(std::ptr::eq(&before.content, &after.content));
    assert!(std::ptr::eq(&before.review, &after.review));
    Ok(())
}
