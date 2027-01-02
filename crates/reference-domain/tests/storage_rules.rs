use reference_domain::{
    ReferenceId,
    attachment::{Attachment, AttachmentMode, AttachmentRole},
    research::{
        Assessment, Decision, ProjectId, ReportId, ResearchAction, ResearchEvent, TargetQuery,
    },
    review::Record,
    worksheet::{
        CellState, Column, Condition, Evidence, Field, FieldId, FieldKind, FieldSpec, ViewKind,
        ViewSpec,
    },
};

#[test]
fn membership_and_screening_depend_on_the_latest_project_event() -> Result<(), &'static str> {
    let id = ReportId([1; 16]);
    let mut first = ResearchEvent {
        project: ProjectId([0; 16]),
        report: id,
        revision: 1,
        recorded_at: 0,
        action: ResearchAction::Joined,
    };
    assert!(first.active());
    assert!(!first.eligible_for_full_review());
    first.action =
        ResearchAction::Screened(Assessment::new(Decision::Include, "").ok_or("decision")?);
    assert!(first.eligible_for_full_review());
    assert!(first.current(Some(&first)));
    let mut removed = first.clone();
    removed.revision += 1;
    removed.action = ResearchAction::Removed;
    assert!(!first.current(Some(&removed)));
    assert!(!removed.current(Some(&removed)));
    assert!(!removed.active());
    let other = ReportId([2; 16]);
    let rows = Record::identify([id].into(), &[other, id, other]);
    assert_eq!(
        rows.iter().map(|r| r.duplicate).collect::<Vec<_>>(),
        [false, true, true]
    );
    let query = TargetQuery::new(&format!("{} AUTHOR phase", id.citation_id()));
    assert!(query.matches("Phase I", "Author", id));
    assert!(!query.matches("Phase I", "Author", other));
    Ok(())
}

#[test]
fn templates_bind_every_reference_to_the_created_field() -> Result<(), &'static str> {
    let id = FieldId(78);
    let field = Field {
        project: ProjectId([0; 16]),
        id,
        revision: 1,
        spec: FieldSpec::new("Flag", FieldKind::Check),
    };
    let mut layout = ViewSpec::new("Checked", ViewKind::Table);
    layout.add_field(FieldId(0));
    layout.sort.push((Column::Field(FieldId(0)), true));
    layout.group = Some(Column::Field(FieldId(0)));
    layout.condition = Some(Condition::Cell(FieldId(0), CellState::Check(true)));
    assert!(layout.clone().bind_fields(&[]).is_none());
    let bound = layout.bind_fields(&[field]).ok_or("template")?;
    assert_eq!(bound.group, Some(Column::Field(id)));
    assert_eq!(bound.sort, [(Column::Field(id), true)]);
    assert_eq!(
        bound.condition,
        Some(Condition::Cell(id, CellState::Check(true)))
    );
    assert!(bound.columns.contains(&(Column::Field(id), 160)));
    Ok(())
}

#[test]
fn evidence_compares_unicode_scalar_ranges_and_allows_unindexed_pages() {
    let source = Evidence {
        attachment_id: 1,
        sha256: "a".repeat(64),
        page: 2,
        printed_page: None,
        range: Some(1..3),
        quote: "\u{03b1}b".into(),
        bounds: None,
    };
    assert!(source.matches_page(None));
    assert!(source.matches_page(Some((2, Some("a\u{03b1}b")))));
    assert!(!source.matches_page(Some((1, Some("a\u{03b1}b")))));
    assert!(!source.matches_page(Some((2, Some("a\u{03b2}b")))));
    assert!(!source.matches_page(Some((2, None))));
}

#[test]
fn relink_requires_confirmation_even_when_restoring_the_expected_bytes_after_an_edit() {
    let file = Attachment {
        source: reference_domain::attachment::AttachmentSource::new(()),
        id: 1,
        work_id: ReferenceId(1),
        name: "x.pdf".into(),
        original_name: "x.pdf".into(),
        role: AttachmentRole::Main,
        mode: AttachmentMode::Managed,
        path: "x.pdf".into(),
        missing: false,
        sha256: Some("expected".into()),
    };
    assert!(!file.relink_requires_confirmation(Some("expected"), "expected"));
    assert!(file.relink_requires_confirmation(Some("edited"), "expected"));
    assert!(file.relink_requires_confirmation(None, "other"));
}

#[test]
fn label_names_reject_controls_before_trimming() {
    use reference_domain::Label;
    assert_eq!(Label::checked_name("  name "), Some("name"));
    assert_eq!(Label::checked_name("name\n"), None);
    assert_eq!(Label::checked_name("   "), None);
}

#[test]
fn recovery_prefers_an_approved_link_then_archived_bytes_or_rescue() {
    use reference_domain::attachment::{RecoverySource::*, recovery_sources};
    let order = |relink, external, automatic, recorded| {
        recovery_sources(relink, external, automatic, recorded).collect::<Vec<_>>()
    };
    assert_eq!(order(true, true, false, true), [Original, Archive]);
    assert_eq!(order(false, true, false, true), [Archive]);
    assert_eq!(order(true, false, false, true), [Archive]);
    assert_eq!(order(true, true, true, true), [Original, Rescue]);
    assert_eq!(order(false, true, false, false), [Rescue]);
}
