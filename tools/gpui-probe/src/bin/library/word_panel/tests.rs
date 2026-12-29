use super::*;

#[test]
fn save_during_load_invalidates_export_and_coalesces_without_overlapping_reads() {
    let mut state = Session::default();
    let first = state.begin(Trigger::Changed).unwrap_or_default();
    assert!(state.finish(first, true));
    let loading = state.begin(Trigger::Poll).unwrap_or_default();
    state.changed_on_disk();
    state.changed_on_disk();
    assert!(!state.current);
    state.settled();
    assert!(state.begin(Trigger::Poll).is_none());
    assert!(!state.finish(loading, true));
    assert!(state.due());
    let latest = state.begin(Trigger::Poll).unwrap_or_default();
    assert!(!state.due());
    assert!(state.finish(latest, true));
    assert!(state.current);
}

#[test]
fn timer_and_old_results_cannot_bypass_debounce_or_resume_a_paused_preview() {
    let mut state = Session::default();
    let loading = state.begin(Trigger::Changed).unwrap_or_default();
    state.changed_on_disk();
    assert!(!state.finish(loading, true));
    assert!(!state.due());
    assert!(state.begin(Trigger::Poll).is_none());
    state.select(Mode::Hold);
    state.settled();
    assert!(!state.due());
    state.resume();
    let latest = state.begin(Trigger::Changed).unwrap_or_default();
    assert!(state.finish(latest, true));
    state.select(Mode::Manual);
    let manual = state.begin(Trigger::Refresh).unwrap_or_default();
    assert!(state.finish(manual, true));
    state.changed_on_disk();
    state.settled();
    assert!(!state.due());
    assert!(state.current);
}

#[test]
fn newer_inputs_discard_inflight_results_and_do_not_queue_repeated_polls() {
    let mut state = Session::default();
    let first = state.begin(Trigger::Changed);
    assert!(first.is_some());
    assert!(state.begin(Trigger::Poll).is_none());
    let latest = state.begin(Trigger::Changed);
    assert_ne!(first, latest);
    assert!(!state.finish(first.unwrap_or_default(), true));
    assert!(!state.current);
    assert!(state.finish(latest.unwrap_or_default(), true));
    assert!(state.current);
    assert!(!state.finish(latest.unwrap_or_default(), false));
    assert!(state.current);
}

#[test]
fn hold_freezes_preview_and_restores_previous_policy_on_resume() {
    let mut state = Session::default();
    let pending = state.begin(Trigger::Changed).unwrap_or_default();
    state.select(Mode::Hold);
    assert!(!state.finish(pending, true));
    assert!(!state.current);
    for action in [Trigger::Poll, Trigger::Changed, Trigger::Refresh] {
        assert!(state.begin(action).is_none());
    }
    state.select(Mode::Manual);
    assert_eq!(state.mode, Mode::Hold);
    state.resume();
    assert_eq!(state.mode, Mode::Auto);
    assert!(state.begin(Trigger::Changed).is_some());
}

#[test]
fn manual_changes_require_explicit_refresh_before_export() {
    let mut state = Session::default();
    state.select(Mode::Manual);
    assert!(state.begin(Trigger::Changed).is_none());
    assert!(state.begin(Trigger::Poll).is_none());
    let id = state.begin(Trigger::Refresh).unwrap_or_default();
    assert!(state.finish(id, true));
    assert!(state.current);
    assert!(state.begin(Trigger::Changed).is_none());
    assert!(!state.current);
    state.select(Mode::Hold);
    state.resume();
    assert_eq!(state.mode, Mode::Manual);
    assert!(state.begin(Trigger::Poll).is_none());
    let id = state.begin(Trigger::Refresh).unwrap_or_default();
    assert!(state.finish(id, false));
    assert!(!state.current);
}

#[test]
fn publication_requires_a_new_path_of_the_expected_kind() -> std::io::Result<()> {
    let temporary = std::env::temp_dir();
    let source = temporary.join(format!("word-panel-{}.docx", std::process::id()));
    std::fs::File::create_new(&source)?;
    let new_doc = source.with_extension("output.docx");
    let bib = source.with_extension("bib");
    assert!(fresh(&source, &source, "docx").is_err());
    assert!(fresh(&new_doc, &source, "docx").is_err());
    assert!(fresh(&source, &new_doc, "docx").is_ok());
    assert!(fresh(&source, &bib, "docx").is_err());
    assert!(fresh(&source, &bib, "bib").is_ok());
    let odt = source.with_extension("odt");
    assert!(fresh(&odt, &new_doc, "odt").is_err());
    assert!(fresh(&odt, &odt, "odt").is_err());
    assert!(fresh(&odt, &source.with_extension("formatted.ODT"), "odt").is_ok());
    std::fs::remove_file(source)
}
