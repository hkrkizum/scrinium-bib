use super::*;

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
    let id = crate::services::research::test_records(&path)?[0].id;
    let chosen = data::candidates(&path, &[id])?;
    let selected = vec![chosen[0].0];
    assert_eq!(STARTERS.len(), 7);
    for (i, starter) in STARTERS.iter().enumerate() {
        let spec = ProjectSpec::new(&format!("P{i}"), starter.name).ok_or("spec")?;
        let result = execute(
            &path,
            None,
            Operation::Create(spec, STARTERS[i].definitions(), selected.clone()),
        )?;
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

#[test]
fn full_review_and_batch_round_trip_from_the_window_without_changing_first_screening() -> Test {
    use reference_domain::review::{FullAssessment, FullDecision, SearchSpec};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("review");
    crate::ui::document_samples::seed(&path)?;
    let paper = crate::services::research::test_records(&path)?.remove(0);
    let id = ReportId::of(&paper.citation_key).ok_or("paper")?;
    let spec = ProjectSpec::new("Trial", "").ok_or("project")?;
    let book = execute(
        &path,
        None,
        Operation::Create(spec, STARTERS[3].definitions(), vec![id]),
    )?
    .book
    .ok_or("create")?;
    let project = Some(book.project.id);
    let search = SearchSpec {
        source: "MEDLINE".into(),
        query: "Exercise".into(),
        date: "2024-02-29".into(),
        target: "abstract".into(),
        method: "literal".into(),
        model: "none".into(),
        index_version: "2".into(),
        duplicate_reason: "same report".into(),
    };
    let batch = Operation::Log(Box::new(search.clone()), vec![id, id]);
    execute(&path, project, batch)?;
    let next = Assessment::new(Decision::Include, "ok").ok_or("include")?;
    let screened = execute(
        &path,
        project,
        Operation::Screen(book.rows[0].latest.clone(), next),
    )?
    .book
    .ok_or("screen")?;
    let event = &screened.rows[0].latest;
    let full = |reason: &str| {
        Operation::Full(
            event.clone(),
            None,
            FullAssessment {
                decision: FullDecision::Exclude,
                reason: reason.into(),
                note: "see p.3".into(),
                study: String::new(),
            },
        )
    };
    assert!(execute(&path, project, full("")).is_err());
    execute(&path, project, full("Protocol"))?;
    assert!(execute(&path, project, full("Stale")).is_err());
    let restored = execute(&path, project, Operation::Select)?
        .book
        .ok_or("reopened")?;
    assert_eq!(&restored.rows[0].latest, event);
    assert_eq!(
        restored.review.current(event).ok_or("full")?.value.reason,
        "Protocol"
    );
    assert_eq!(restored.review.batches[0].spec, search);
    let (primary, second) = execute(&path, project, Operation::History(id))?
        .history
        .ok_or("trail")?;
    assert_eq!(primary.last(), Some(event));
    assert_eq!(second.last(), restored.review.current(event));
    let flow = restored.review.flow(&restored.rows);
    assert_eq!(flow.duplicates, [id]);
    assert_eq!(flow.full_excluded, [id]);
    Ok(())
}

#[test]
fn untouched_reports_precede_holds_and_a_saved_full_decision_leaves_the_queue() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("queue");
    crate::ui::document_samples::seed(&path)?;
    let works = crate::services::research::test_records(&path)?;
    let ids = works
        .iter()
        .take(3)
        .map(|p| ReportId::of(&p.citation_key).ok_or("id"))
        .collect::<Result<Vec<_>, _>>()?;
    let p = ProjectSpec::new("Queue", "").ok_or("project")?;
    let book = execute(
        &path,
        None,
        Operation::Create(p, STARTERS[3].definitions(), ids),
    )?
    .book
    .ok_or("book")?;
    let mut rows = book.rows.clone();
    rows[0].latest.action =
        ResearchAction::Screened(Assessment::new(Decision::Hold, "").ok_or("hold")?);
    assert_eq!(
        screening::next(&rows, &book, None, false),
        Some(rows[1].clone())
    );
    let accepted = ResearchAction::Screened(Assessment::new(Decision::Include, "").ok_or("yes")?);
    for row in &mut rows[1..] {
        row.latest.action = accepted.clone();
    }
    assert!(screening::next(&rows, &book, None, false).is_none());
    assert_eq!(
        screening::next(&rows, &book, None, true),
        Some(rows[1].clone())
    );
    rows[1].latest.action =
        ResearchAction::Screened(Assessment::new(Decision::Exclude, "Age").ok_or("no")?);
    assert!(screening::next(&rows[..2], &book, None, true).is_none());
    Ok(())
}

#[test]
fn narrow_research_tabs_replace_the_sidebar_and_stack_extraction_fields() {
    for width in [440., 640., 740.] {
        let pane = ResearchPane {
            origin: 810.,
            width,
        };
        assert!(pane.compact());
        assert_eq!(pane.fields(365.), None);
    }
}

#[test]
fn extraction_splitter_is_relative_to_its_own_tab_group() {
    for origin in [0., 810.] {
        let pane = ResearchPane {
            origin,
            width: 800.,
        };
        assert!(!pane.compact());
        assert_eq!(pane.fields(365.), Some(308.));
        assert_eq!(pane.drag(origin + 520.), Some(280.));
        assert_eq!(pane.drag(origin + 805.), Some(245.));
    }
    let popup = ResearchPane {
        origin: 0.,
        width: 1150.,
    };
    assert_eq!(popup.fields(365.), Some(365.));
}

#[test]
fn research_sidebar_remembers_sections_across_resizing_and_editing() {
    let wide = ResearchPane {
        origin: 805.,
        width: 795.,
    };
    let narrow = ResearchPane {
        width: 440.,
        ..wide
    };
    let mut nav = ResearchSidebar::default();
    assert_eq!(nav.layout(wide, true), Some(Navigation::Sidebar));
    assert_eq!(nav.layout(narrow, true), Some(Navigation::Toolbar));
    nav.projects.toggle();
    nav.panel.toggle();
    assert_eq!(nav.layout(wide, false), Some(Navigation::Rail));
    assert_eq!(nav.layout(narrow, true), Some(Navigation::IconBar));
    assert_eq!(nav.layout(narrow, false), None);
    nav.panel.toggle();
    assert_eq!(nav.layout(wide, false), Some(Navigation::Sidebar));
    assert!(!nav.projects.is_open());
    assert!(nav.tools.is_open());
    assert!(ResearchSidebar::default().projects.is_open());
}
