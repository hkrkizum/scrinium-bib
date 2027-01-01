use super::*;
use crate::ui::styles::{Output, document, model::samples};
use reference_application::Library;
use crate::services::operations::fixtures::SqliteStore;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn initial() -> Choice {
    Choice {
        title: "Default".into(),
        id: "http://www.zotero.org/styles/nlm-citation-sequence".into(),
        revision: String::new(),
        locale: "en-US".into(),
    }
}

#[test]
fn a_filtered_out_draft_can_preview_its_saved_work_but_never_a_different_row() -> TestResult {
    let record = samples(Some(0))?.remove(0);
    let editing = Some(record.id);
    let panel = Panel::Preview(crate::ui::inspector::Preview::new(&record));
    assert_eq!(displayed(&panel, None, editing), editing);
    assert_eq!(displayed(&panel, editing, None), editing);
    assert_eq!(displayed(&panel, None, None), None);
    assert_eq!(displayed(&panel, Some(ReferenceId(42)), editing), None);
    assert_eq!(displayed(&Panel::Editing, None, editing), None);
    Ok(())
}

#[test]
fn navigation_refresh_and_style_changes_discard_old_previews() -> TestResult {
    let mut state = Detail::default();
    let mut key = Request {
        id: ReferenceId(20),
        source: 1,
        choice: initial(),
    };
    let first = state.start(Some(key.clone())).ok_or("first")?;
    assert!(state.start(Some(key.clone())).is_none());
    key.id = ReferenceId(42);
    let second = state.start(Some(key.clone())).ok_or("second")?;
    assert!(!state.accept(first, Err("styles-catalog")));
    assert!(state.accept(second, Err("styles-missing")));
    assert!(state.answer.is_some());
    key.source += 1;
    let refreshed = state.start(Some(key.clone())).ok_or("refresh")?;
    assert!(state.answer.is_none());
    key.choice.locale = "ja-JP".into();
    let changed = state.start(Some(key)).ok_or("changed")?;
    assert!(!state.accept(refreshed, Err("styles-catalog")));
    state.start(None);
    assert!(!state.accept(changed, Err("styles-catalog")));
    assert!(state.answer.is_none());
    Ok(())
}

#[test]
fn only_the_displayed_saved_work_drives_both_documents_and_trials_are_local() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let catalog = Catalog::open(dir.path().join("styles"))?;
    let mut library = Library::new(SqliteStore::open(&db)?);
    let mut records = samples(None)?;
    let id = library.register("demo", &records[0].bibliography)?;
    library.register("other", &records[1].bibliography)?;
    records[0].bibliography.title = "Unsaved".into();
    let mut base = initial();
    let nlm = render_selection(&catalog, &db, &[id], &base)?;
    assert_eq!(nlm.bibliography_ids, [id]);
    assert_eq!(document(&nlm, Output::Citation)?.plain, "(1)");
    let bib = document(&nlm, Output::Bibliography)?.plain;
    assert!(bib.contains("Indexing field notes"));
    assert!(!bib.contains("Unsaved"));
    base.revision = "stale".into();
    assert!(matches!(
        render_selection(&catalog, &db, &[id], &base),
        Err("styles-missing")
    ));
    let apa = trial(&base, "http://www.zotero.org/styles/apa", "APA");
    let output = render_selection(&catalog, &db, &[id], &apa)?;
    assert!(document(&output, Output::Citation)?.plain.contains("Rowan"));
    assert_eq!(apa.locale, base.locale);
    assert_eq!(base.revision, "stale");
    assert_eq!(base.id, initial().id);
    assert!(matches!(
        render_selection(&catalog, &db, &[ReferenceId(100)], &apa),
        Err("styles-pick")
    ));
    Ok(())
}
