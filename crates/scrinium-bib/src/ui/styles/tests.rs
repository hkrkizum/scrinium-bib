use super::{
    contract::{Filters, Output, Source},
    model::*,
};
use reference_citation::catalog::Catalog;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn key_actions_follow_the_selected_count() {
    use super::launcher::key_copy_enabled;
    for (count, key, citation) in [(0, false, false), (1, true, true), (2, false, true)] {
        assert_eq!(key_copy_enabled(count, false), key);
        assert_eq!(key_copy_enabled(count, true), citation);
    }
}

#[test]
fn reopening_the_manager_keeps_the_manuscript_unless_given_a_new_source() {
    use super::launcher::manuscript_requested;
    use reference_domain::ReferenceId;

    // The menu, header and settings all pass no selection and no batch.
    assert!(!manuscript_requested(&[], false));
    assert!(manuscript_requested(&[ReferenceId(18)], false));
    assert!(manuscript_requested(
        &[ReferenceId(7), ReferenceId(8)],
        true
    ));
    assert!(manuscript_requested(&[], true));
}

#[test]
fn blocked_source_requests_explain_why_the_previous_manuscript_is_still_active() {
    use super::reload_warning;

    assert_eq!(reload_warning(false, false, false), None);
    for (busy, editing, composing) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let warning = reload_warning(busy, editing, composing);
        assert!(warning.is_some_and(|text| text.contains("\u{51fa}\u{529b}\u{5bfe}\u{8c61}")));
    }
}

#[test]
fn samples_can_only_switch_to_real_works_through_an_explicit_selection() {
    use super::Action;

    assert!(!Action::Reload.available_for_source(true, false));
    assert!(Action::UseSelection.available_for_source(true, false));
    assert!(Action::Reload.available_for_source(false, false));
    assert!(Action::UseSelection.available_for_source(false, false));
    assert!(Action::Reload.available_for_source(false, true));
    assert!(!Action::UseSelection.available_for_source(false, true));
}

#[test]
fn preserve_ime_composition_before_any_locator_replacement() {
    use super::Action;
    for action in [
        Action::Reload,
        Action::UseSelection,
        Action::AppendSelection,
        Action::Papers,
        Action::Quarto,
        Action::Open(3),
        Action::Item(2),
        Action::Move(2, 1),
        Action::Site(super::manuscript::SiteEdit::Repeat),
        Action::Sample(None),
        Action::Sample(Some(1)),
    ] {
        assert!(action.blocked_by_locator(true), "{action:?}");
        assert!(!action.blocked_by_locator(false), "{action:?}");
    }
    assert!(!Action::Favorite("style".into()).blocked_by_locator(true));
}

#[test]
fn same_records_and_style_drive_preview_and_export() -> TestResult {
    let work = samples(None)?;
    assert_eq!(work.len(), 5);
    let rendered = format(reference_citation::BUILTINS[0], "", &work, &[])?;
    let text = document(&rendered, Output::Bibliography)?;
    assert_eq!(text.plain.lines().count(), 5);
    assert!(text.plain.contains("J Fict Arch"));
    let citation = document(&rendered, Output::Citation)?;
    assert!(citation.plain.starts_with("(1"));
    assert!(format(reference_citation::BUILTINS[1], "", &work, &["1".into()]).is_err());
    Ok(())
}

#[test]
fn locators_move_with_works_not_rows() -> TestResult {
    let mut work = samples(None)?;
    let id = work[1].id;
    let mut pages = vec!["".into(); work.len()];
    pages[1] = "27".into();
    assert!(reorder(&mut work, &mut pages, 1, 0));
    assert_eq!(work[0].id, id);
    assert_eq!(pages[0], "27");
    assert!(!reorder(&mut work, &mut pages, 0, 20));
    let instance = format(reference_citation::BUILTINS[1], "", &work, &pages)?;
    assert!(document(&instance, Output::Citation)?.plain.contains("27"));
    Ok(())
}

#[test]
fn style_filters_intersect_and_recents_keep_usage_order() -> TestResult {
    let dir = tempfile::tempdir()?;
    let catalog = Catalog::open(dir.path())?;
    let id = |name: &str| format!("http://www.zotero.org/styles/{name}");
    let recent = [id("nature"), id("apa")];
    let mut f = Filters {
        source: Source::Recent,
        ..Default::default()
    };
    let results = filtered(&catalog, &f, "", &[], &recent);
    assert_eq!(
        results.iter().map(|x| x.id.clone()).collect::<Vec<_>>(),
        recent
    );
    f.format = Some("author-date".into());
    assert_eq!(filtered(&catalog, &f, "APA", &[], &recent).len(), 1);
    f.subject = Some("no-such-field".into());
    assert!(filtered(&catalog, &f, "", &[], &recent).is_empty());
    f = Filters {
        source: Source::Favorites,
        ..Default::default()
    };
    assert!(filtered(&catalog, &f, "APA", &[], &recent).is_empty());
    Ok(())
}

#[test]
fn stale_or_missing_default_never_switches_to_an_unrelated_style() -> TestResult {
    let dir = tempfile::tempdir()?;
    let catalog = Catalog::open(dir.path())?;
    let name = &catalog.styles()[0].id;
    let valid = catalog.resolve(name)?;
    assert_eq!(pinned(&catalog, name, "")?.revision, valid.revision);
    assert!(pinned(&catalog, name, "different").is_err());
    assert!(pinned(&catalog, "unknown", "").is_err());
    Ok(())
}

#[test]
fn a_preview_expires_on_reselection_even_with_the_same_query_generation() {
    use reference_domain::ReferenceId;
    let first = ReferenceId(11);
    let next = ReferenceId(22);
    let selection = Selection::new(4, &[first, next], Some(next));
    assert!(selection.matches(4, &[first, next], Some(next)));
    assert!(!selection.matches(4, &[next, first], Some(next)));
    assert!(!selection.matches(4, &[first], Some(first)));
    assert!(!selection.matches(4, &[first, next], Some(first)));
    assert!(!selection.matches(5, &[first, next], Some(next)));
}

#[test]
fn resort_expires_row_requests_without_invalidating_the_citation_source() {
    let mut results = crate::ui::table::Table::default();
    let mut generation = 0;
    results.restart(&mut generation, false);
    let ids = [
        reference_domain::ReferenceId(14),
        reference_domain::ReferenceId(2),
    ];
    let selection = Selection::new(results.source_revision, &ids, Some(ids[1]));
    results.restart(&mut generation, true);
    assert_eq!(generation, 2);
    assert!(selection.matches(results.source_revision, &ids, Some(ids[1])));
    results.restart(&mut generation, false);
    assert!(!selection.matches(results.source_revision, &ids, Some(ids[1])));
}

#[test]
fn four_citations_at_three_sites_render_each_locator_and_one_bibliography() -> TestResult {
    let records = samples(None)?;
    let works = [0, 1, 2, 0].map(|i| records[i].clone());
    let pages = ["41", "42", "67", "145"].map(str::to_owned);
    let sites = [2, 3].into();
    let xml = reference_citation::BUILTINS[1];
    let mut output = format_sites(xml, "en-US", &works, &pages, &sites)?;
    assert_eq!(output.citations.len(), 3);
    assert_eq!(output.bibliography_ids.len(), 3);
    let citations = document(&output, Output::Citation)?.plain;
    let lines = citations.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 3);
    assert!(lines[0].contains("41") && lines[0].contains("42"));
    assert!(lines[1].contains("67"));
    assert!(lines[2].contains("145"));
    assert_eq!(
        document(&output, Output::Bibliography)?
            .plain
            .lines()
            .count(),
        3
    );
    super::preflight::prepare(&mut output, &works);
    assert!(!output.warnings.iter().any(|w| w.message == "Duplicate DOI"));
    let rows = super::preflight::rows(&works, &pages, &output);
    let last = rows
        .iter()
        .find(|r| r.item == 3)
        .ok_or("missing citation")?;
    assert!(!last.printed.is_empty());
    assert_eq!(last.locator, "145");
    assert!(format_sites(xml, "en-US", &works, &pages, &Default::default()).is_err());
    assert!(format_sites(xml, "en-US", &works, &pages, &[0, 3].into()).is_err());
    Ok(())
}

#[test]
fn slow_reorder_keeps_the_output_source_until_the_result_arrives() {
    let mut table = crate::ui::table::Table::default();
    let mut generation = 0;
    table.restart(&mut generation, false);
    assert!(!table.scope_ready());
    table.ready = true;
    for _ in 0..2 {
        table.restart(&mut generation, true);
        assert!(table.current().is_none());
        assert!(table.scope_ready());
    }
    table.restart(&mut generation, false);
    assert!(!table.scope_ready());
    table.restart(&mut generation, true);
    assert!(!table.scope_ready());
}

#[test]
fn mixed_language_example_keeps_both_sources_in_one_cluster() -> TestResult {
    let works = samples(Some(5))?;
    assert_eq!(works.len(), 2);
    assert_eq!(works[0].id.0, 1);
    assert_eq!(works[1].id.0, 4);
    let pages = ["145".into(), "16".into()];
    for language in ["ja-JP", "en-US"] {
        let preview = format(reference_citation::BUILTINS[1], language, &works, &pages)?;
        let body = document(&preview, Output::Citation)?.plain;
        assert!(body.contains("145") && body.contains("16"), "{body}");
        let text = document(&preview, Output::Bibliography)?.plain;
        assert!(
            text.contains("Rowan") && text.contains("\u{5c71}\u{7530}"),
            "{text}"
        );
        assert!(text.contains("10.0000/example.2024.001"), "{text}");
        let nlm = format(reference_citation::BUILTINS[0], language, &works, &[])?;
        let text = document(&nlm, Output::Bibliography)?.plain;
        assert!(
            text.contains("J Fict Arch") && text.contains("00000000"),
            "{text}"
        );
        assert!(
            text.contains("142-9") || text.contains("142\u{2013}9"),
            "{text}"
        );
    }
    Ok(())
}
