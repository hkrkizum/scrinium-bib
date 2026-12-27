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
    assert!(verify(&path, std::slice::from_ref(&picked)));
    session.begin();
    assert!(session.current().is_none());
    SqliteStore::open_existing(&path)?.move_to_trash(&[picked.id])?;
    assert!(!verify(&path, std::slice::from_ref(&picked)));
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

const LIBRARY: &str = "0123456789abcdef0123456789abcdef";

#[test]
fn editing_requires_original_sources_and_rechecks_only_retained_items() -> Test {
    use reference_word::protocol::{Choice, Cluster, Work};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite3");
    fixture(&path)?;
    let first = lookup(&path, "sky")?.works.pop().ok_or("sky")?;
    let mut store = SqliteStore::open_existing(&path)?;
    let mut second = first.bibliography.clone();
    second.title = "Aurora".into();
    let added = store
        .insert(&CitationKey::new("dawn").ok_or("key")?, &second)?
        .ok_or("duplicate")?;
    let work = lookup(&path, "dawn")?.works.pop().ok_or("dawn")?;
    let original = Cluster {
        works: vec![Work::new(LIBRARY, &work)?, Work::new(LIBRARY, &first)?],
        options: Options {
            page: "12-13".into(),
            prefix: "see ".into(),
            suffix: " and others".into(),
            suppress_author: true,
            suppress_year: true,
            suppress_title: true,
        },
    };
    let mut edit = Selection::existing(&path, LIBRARY, &original).ok_or("edit")?;
    assert_eq!(edit.works, [work, first.clone()]);
    assert_eq!(edit.options, original.options);
    assert!(Selection::existing(&path, "1123456789abcdef0123456789abcdef", &original).is_none());
    assert_eq!(
        edit.choice(&path, LIBRARY, Mode::Correct),
        Choice::Unavailable
    );
    edit.works.remove(0);
    store.move_to_trash(&[added])?;
    assert!(Selection::existing(&path, LIBRARY, &original).is_none());
    let Choice::Cite(cluster) = edit.choice(&path, LIBRARY, Mode::Edit) else {
        return Err("removed references must not block an edit".into());
    };
    assert_eq!(cluster.works, vec![Work::new(LIBRARY, &first)?]);
    assert_eq!(cluster.options, original.options);
    edit.options = Options::default();
    assert!(matches!(
        edit.choice(&path, LIBRARY, Mode::Correct),
        Choice::Selected(_)
    ));
    store.move_to_trash(&[first.id])?;
    assert_eq!(edit.choice(&path, LIBRARY, Mode::Edit), Choice::Unavailable);
    Ok(())
}

#[test]
fn invalid_modifiers_are_not_silently_changed() {
    for input in [
        "a\\b".to_owned(),
        "\"".to_owned(),
        "a\nb".to_owned(),
        "x".repeat(97),
    ] {
        assert!(
            Options {
                suffix: input,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
}

#[test]
fn pdf_is_resolved_only_from_a_live_bound_record() -> Test {
    use reference_storage::{AttachmentMode, AttachmentRole};
    use reference_word::protocol::{Cluster, Request, Work};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite3");
    fixture(&path)?;
    let library = SqliteStore::bind_word(&path)?;
    let row = lookup(&path, "sky")?.works.pop().ok_or("sky")?;
    let cluster = Cluster {
        works: vec![Work::new(&library, &row)?],
        options: Options::default(),
    };
    let request = Request::existing(42, Mode::Pdf, "sample.docx", 1, cluster.clone())?;
    let resolve = |identity: &str, req: &Request| crate::word_pdf::resolve(&path, identity, req);
    assert!(resolve(&library, &request).is_none());
    let pdf = dir.path().join("main.pdf");
    fs::write(&pdf, b"%PDF-1.7 version")?;
    let mut db = SqliteStore::open_existing(&path)?;
    let item = db.attach(row.id, &pdf, AttachmentRole::Main, AttachmentMode::Managed)?;
    assert_eq!(resolve(&library, &request), Some(vec![item.path]));
    assert!(resolve(LIBRARY, &request).is_none());
    assert!(
        resolve(
            &library,
            &Request::existing(42, Mode::Edit, "sample.docx", 1, cluster)?
        )
        .is_none()
    );
    db.move_to_trash(&[row.id])?;
    assert!(resolve(&library, &request).is_none());
    Ok(())
}
