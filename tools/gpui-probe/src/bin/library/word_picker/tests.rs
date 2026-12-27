use super::*;
use reference_application::{ReferenceStore, TrashStore};
use reference_domain::{Bibliography, CitationKey, ReferenceKind};
use std::fs;

type Test = Result<(), Box<dyn std::error::Error>>;

fn fixture(path: &Path) -> Test {
    let mut db = SqliteStore::open(path)?;
    let work = Bibliography {
        kind: ReferenceKind::JournalArticle,
        title: "Cloud atlas".into(),
        authors: vec![Author::Organization("Archive Group".into())],
        year: Some(2024),
        container_title: Some("Weather Review".into()),
        doi: Some("10.5555/study".into()),
        pmid: Some("002456".into()),
        abstract_text: Some("Secret".into()),
        metadata: vec![],
    };
    for key in ["sky", "removed"] {
        let id = db
            .insert(&CitationKey::new(key).ok_or("invalid key")?, &work)?
            .ok_or("duplicate")?;
        if key == "removed" {
            db.move_to_trash(&[id])?;
        }
    }
    Ok(())
}

#[test]
fn lookup_only_uses_public_fields_in_an_existing_library() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite3");
    assert!(lookup(&path, "").is_err());
    assert!(!path.exists());
    fixture(&path)?;
    let bytes = fs::read(&path)?;
    for term in [
        "",
        "cloud",
        "Archive 2024",
        "atlas group",
        "weather",
        "https://doi.org/10.5555/STUDY",
        "002456",
        "sky",
    ] {
        let found = lookup(&path, term)?;
        assert_eq!(found.total, 1, "{term}");
        let record = found.works.first().ok_or("missing")?;
        assert_eq!(record.citation_key.as_str(), "sky");
        let line = summary(record);
        assert!(line.contains("Archive Group") && line.contains("2024"));
        assert!(!line.contains("Secret"));
    }
    for term in ["Secret", "removed", "title:\"Cloud\"", "Cloud OR sky"] {
        assert_eq!(lookup(&path, term)?.total, 0, "{term}");
    }
    assert_eq!(bytes, fs::read(&path)?);
    assert_eq!(dir.path().read_dir()?.count(), 1);
    Ok(())
}

#[test]
fn stale_search_and_in_flight_confirmation_never_accept_a_previous_row() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite3");
    fixture(&path)?;
    let mut session = Session::default();
    let old = session.begin();
    let latest = session.begin();
    session.accept(old, lookup(&path, "sky"));
    assert!(session.current().is_none());
    session.accept(latest, lookup(&path, ""));
    session.move_by(-1);
    let picked = session.current().ok_or("row")?.clone();
    assert!(verify(&path, &picked));
    session.begin();
    assert!(session.current().is_none());
    SqliteStore::open_existing(&path)?.move_to_trash(&[picked.id])?;
    assert!(!verify(&path, &picked));
    Ok(())
}

#[test]
fn cancel_and_timeout_finish_only_once() {
    let count = Rc::new(Cell::new(0));
    let observed = count.clone();
    let completion = Completion::new(move |work| {
        assert!(work.is_none());
        observed.set(observed.get() + 1);
    });
    let timeout = completion.clone();
    completion.send(None);
    timeout.send(None);
    assert_eq!(count.get(), 1);
}

#[test]
fn keyboard_navigation_stays_on_the_visible_page() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite3");
    fixture(&path)?;
    let mut store = SqliteStore::open_existing(&path)?;
    let data = store.list()?.pop().ok_or("missing")?.bibliography;
    for index in 0..MAX_RESULTS {
        store.insert(
            &CitationKey::new(format!("key-{index}")).ok_or("key")?,
            &data,
        )?;
    }
    let mut session = Session::default();
    let id = session.begin();
    session.accept(id, lookup(&path, ""));
    assert_eq!(session.matches.total, MAX_RESULTS + 1);
    assert_eq!(session.matches.works.len(), MAX_RESULTS);
    session.move_by(1);
    assert_eq!(session.selected, 1);
    session.move_by(100);
    assert_eq!(session.selected, MAX_RESULTS - 1);
    session.move_by(-100);
    assert_eq!(session.selected, 0);
    Ok(())
}

#[test]
fn shows_the_active_library_and_document_without_private_paths() {
    assert_eq!(
        library_name(Path::new("home/review/library.sqlite3")),
        "review"
    );
    assert_eq!(
        library_name(Path::new("home/manual.sqlite3")),
        "manual.sqlite3"
    );
    assert_ne!(label("insert"), "insert");
    assert_ne!(label("cancel"), "cancel");
}
