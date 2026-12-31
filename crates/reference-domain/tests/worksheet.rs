//! Inputs for the same worksheet must have the same meaning in every view.
use reference_domain::citation_id;
use reference_domain::worksheet::{Cell, FieldKind, FieldSpec};

#[test]
fn zero_and_three_absence_states_are_distinct_for_number_fields() {
    let spec = FieldSpec::new("Participants", FieldKind::Number);
    for cell in [
        Cell::Empty,
        Cell::Missing,
        Cell::NotApplicable,
        Cell::Value("0".into()),
    ] {
        assert!(spec.accepts(&cell));
    }
    for invalid in [
        "", " ", "NaN", "-inf", "1e900", "ten", "1,000", "5 kg", "1e-900",
    ] {
        assert!(!spec.accepts(&Cell::Value(invalid.into())), "{invalid}");
    }
    for valid in ["0", "-12.5", "1e-3", "0.00"] {
        assert!(spec.accepts(&Cell::Value(valid.into())), "{valid}");
    }
}

#[test]
fn field_types_check_real_dates_links_choices_and_ids() {
    let accepts =
        |kind, value: &str| FieldSpec::new("Field", kind).accepts(&Cell::Value(value.into()));
    for date in ["2024-02-29", "2000-02-29", "1999-12-31"] {
        assert!(accepts(FieldKind::Date, date));
    }
    for date in [
        "2026-02-29",
        "1900-02-29",
        "0000-01-01",
        "2026-04-31",
        "2026-9-1",
        "2026-00-01",
        "2026-01-00",
    ] {
        assert!(!accepts(FieldKind::Date, date));
    }
    assert!(accepts(FieldKind::Text, "First\nSecond"));
    assert!(!accepts(FieldKind::Text, "nul\0"));
    assert!(accepts(FieldKind::Check, "true"));
    assert!(accepts(FieldKind::Check, "false"));
    assert!(!accepts(FieldKind::Check, "2"));
    assert!(accepts(FieldKind::Url, "https://example.org/trial"));
    for url in [
        "file:///path",
        "http://",
        "https://?query",
        "https://bad host",
        "https://a:b@c",
        "javascript:alert(0)",
    ] {
        assert!(!accepts(FieldKind::Url, url));
    }
    assert!(accepts(FieldKind::Reference, &citation_id([1; 16])));
    assert!(!accepts(FieldKind::Reference, "alias"));

    let mut spec = FieldSpec::new("Design", FieldKind::Single);
    assert!(!spec.is_valid());
    spec.choices = vec!["RCT".into(), "Cohort".into()];
    assert!(spec.is_valid());
    assert!(spec.accepts(&Cell::Value("RCT".into())));
    assert!(!spec.accepts(&Cell::Value("RCT,Cohort".into())));
    spec.kind = FieldKind::Multiple;
    assert!(spec.accepts(&Cell::Value("RCT, Cohort".into())));
    for invalid in ["RCT,Cohort,", "RCT,RCT", "RCT, Novel"] {
        assert!(!spec.accepts(&Cell::Value(invalid.into())));
    }
    spec.choices.push("RCT".into());
    assert!(!spec.is_valid());
}

#[test]
fn views_apply_visible_filter_group_numeric_order_and_stable_ties() -> Result<(), &'static str> {
    use reference_domain::ReferenceId;
    use reference_domain::research::{
        ProjectId, ReportId, ResearchAction, ResearchEvent, ResearchRow,
    };
    use reference_domain::worksheet::{Cells, Column, Field, FieldId, ViewKind, ViewSpec};

    let project = ProjectId([1; 16]);
    let field = Field {
        project,
        id: FieldId(1),
        revision: 1,
        spec: FieldSpec::new("N", FieldKind::Number),
    };
    let n = Column::Field(field.id);
    let mut view = ViewSpec::new("Trials", ViewKind::Board);
    view.columns.push((n, 75));
    view.group = Some(Column::Year);
    view.sort = vec![(n, true), (Column::Title, false)];
    view.filter = "triAL".into();
    let mut rows = Vec::new();
    let mut cells = Cells::new();
    for (token, year, title, value) in [
        (2, 2024, "Trial A", "2"),
        (3, 2024, "trial A", "12"),
        (4, 2023, "Trial C", "1"),
        (5, 2024, "Control", "15"),
        (1, 2024, "Trial B", "2"),
        (6, 2024, "Trial A", "2"),
    ] {
        let report = ReportId([token; 16]);
        rows.push(ResearchRow {
            latest: ResearchEvent {
                project,
                report,
                revision: 1,
                recorded_at: 1,
                action: ResearchAction::Joined,
            },
            work: ReferenceId(token.into()),
            year: Some(year),
            title: title.into(),
        });
        cells.insert((report, field.id), Cell::Value(value.into()));
    }
    let mut fields = [field];
    assert!(view.is_valid(&fields));
    view.apply(&mut rows, &fields, &cells);
    assert_eq!(
        rows.iter().map(|r| r.work.0).collect::<Vec<_>>(),
        [4, 3, 2, 6, 1]
    );
    assert_eq!(Column::Decision.display(&rows[0], &cells), "unreviewed");
    assert_eq!(n.display(&rows[0], &cells), "1");
    view.filter = "12".into();
    view.apply(&mut rows, &fields, &cells);
    assert_eq!(rows.len(), 1);
    fields[0].spec.hidden = true;
    view.apply(&mut rows, &fields, &cells);
    assert!(rows.is_empty());
    view.columns.remove(0);
    assert!(!view.is_valid(&fields));
    Ok(())
}

#[test]
fn board_falls_back_to_decision_when_group_is_hidden_and_combines_numeric_aliases()
-> Result<(), &'static str> {
    use reference_domain::ReferenceId;
    use reference_domain::research::{
        Assessment, Decision, ProjectId, ReportId, ResearchAction, ResearchEvent, ResearchRow,
    };
    use reference_domain::worksheet::{Cells, Column, Field, FieldId, ViewKind, ViewSpec};
    let project = ProjectId([2; 16]);
    let mut fields = [Field {
        project,
        id: FieldId(1),
        revision: 1,
        spec: FieldSpec::new("N", FieldKind::Number),
    }];
    let mut spec = ViewSpec::new("Review", ViewKind::Board);
    let group = Column::Field(fields[0].id);
    spec.columns.push((group, 96));
    spec.group = Some(group);
    spec.sort.push((Column::Title, false));
    let mut cells = Cells::new();
    let mut rows = Vec::new();
    for (token, title, number) in [(1, "A", "2"), (2, "B", "2.0"), (3, "C", "1")] {
        let report = ReportId([token; 16]);
        let action = if token == 2 {
            ResearchAction::Screened(Assessment::new(Decision::Include, "").ok_or("screen")?)
        } else {
            ResearchAction::Joined
        };
        cells.insert((report, fields[0].id), Cell::Value(number.into()));
        rows.push(ResearchRow {
            latest: ResearchEvent {
                project,
                report,
                revision: 1,
                recorded_at: 1,
                action,
            },
            work: ReferenceId(token.into()),
            year: None,
            title: title.into(),
        });
    }
    let mut board = rows.clone();
    fields[0].spec.hidden = true;
    spec.apply(&mut board, &fields, &cells);
    assert_eq!(
        board.iter().map(|r| r.work.0).collect::<Vec<_>>(),
        [2, 1, 3]
    );
    fields[0].spec.hidden = false;
    spec.apply(&mut rows, &fields, &cells);
    assert_eq!(rows.iter().map(|r| r.work.0).collect::<Vec<_>>(), [3, 1, 2]);
    assert!(group.same_group(&rows[1], &rows[2], &fields, &cells));
    assert!(!group.same_group(&rows[0], &rows[2], &fields, &cells));
    spec.filter = "Eligible".into();
    spec.apply_with_labels(&mut rows, &fields, &cells, |col, row| {
        if col == Column::Decision && row.work == ReferenceId(2) {
            Some("eligible".into())
        } else {
            None
        }
    });
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].work, ReferenceId(2));
    Ok(())
}
