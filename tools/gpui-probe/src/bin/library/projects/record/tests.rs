use super::*;
use reference_application::Library;
use reference_citation::quarto::Format;
use reference_domain::{Author, Bibliography, MetadataField, ReferenceKind};

type Test = Result<(), Box<dyn std::error::Error>>;

fn item() -> Bibliography {
    Bibliography {
        title: "A test".into(),
        kind: ReferenceKind::JournalArticle,
        year: Some(2024),
        authors: vec![Author::Organization("A group".into())],
        doi: Some("10.1234/sample".into()),
        pmid: Some("12345".into()),
        container_title: None,
        abstract_text: Some("private".into()),
        metadata: vec![MetadataField {
            name: "notes".into(),
            value: "private".into(),
            author: None,
        }],
    }
}

#[test]
fn portable_versions_do_not_restore_local_ids_or_write_permissions() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut lib = Library::new(SqliteStore::open(&db)?);
    let id = lib.register("NewA", &item())?;
    let work = SqliteStore::read_selection(&db, &[id])?.remove(0);
    let entry = Entry::new("OldA", &work)?;
    let mut old = Snapshot {
        schema: VERSION.into(),
        saved: 1,
        name: "Article".into(),
        target: "refs.json".into(),
        target_sha256: "a".repeat(64),
        format: store::ProjectFormat::Quarto(Format::CslJson),
        syntax: Syntax::Pandoc,
        style: Style::default(),
        entries: vec![entry],
        external: vec!["Adopted".into()],
        positions: None,
    };
    let file = dir.path().join("old.json");
    old.save(&file)?;
    assert!(old.save(&file).is_err());
    let raw = std::fs::read_to_string(&file)?;
    for field in [
        "private",
        "sqlite3",
        "word_identity",
        "auto",
        "reference_id",
    ] {
        assert!(!raw.contains(field));
    }
    let saved = Snapshot::load(&file)?;
    assert_eq!(saved, old);
    assert_eq!(saved.matches(&db)?, [("OldA".to_string(), Some(id))]);
    assert!(saved.compare(&saved).contains(label("record-same")));
    let new_db = dir.path().join("moved.sqlite3");
    let mut moved = Library::new(SqliteStore::open(&new_db)?);
    let mut unrelated = item();
    unrelated.title = "Different work".into();
    unrelated.doi = None;
    unrelated.pmid = None;
    moved.register("NewA", &unrelated)?;
    let new = moved.register("Other", &item())?;
    assert_ne!(id, new);
    assert_eq!(saved.matches(&new_db)?, [("OldA".to_string(), Some(new))]);
    old.target_sha256 = "b".repeat(64);
    assert!(old.compare(&saved).contains(label("record-bytes")));
    old.entries[0].csl["title"] = "Changed".into();
    old.style.revision = "2".into();
    let diff = old.compare(&saved);
    assert!(diff.contains("OldA") && diff.contains(label("record-style")));
    assert_eq!(old.matches(&db)?[0].1, None);
    old.target = "../foreign.json".into();
    assert!(old.save(&dir.path().join("unsafe.json")).is_err());
    std::fs::write(&file, raw.replace("OldA", "invalid key"))?;
    assert!(Snapshot::load(&file).is_err());
    Ok(())
}

#[test]
fn same_title_and_doi_never_choose_between_duplicate_candidates() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut lib = Library::new(SqliteStore::open(&db)?);
    let id = lib.register("NewA", &item())?;
    lib.register("Second", &item())?;
    let work = SqliteStore::read_selection(&db, &[id])?.remove(0);
    let entry = Entry::new("OldA", &work)?;
    assert_eq!(match_entries(&db, &[entry])?, [("OldA".into(), None)]);
    Ok(())
}

#[test]
fn archived_output_and_locators_do_not_claim_a_false_match() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut lib = Library::new(SqliteStore::open(&db)?);
    let id = lib.register("alpha", &item())?;
    let target = dir.path().join("references.json");
    let project = &store::Project::archived(dir.path(), &db, id, Format::CslJson)?;
    let chapter = dir.path().join("body.qmd");
    let put = |text: &str| {
        std::fs::write(
            &chapter,
            format!("---\nbibliography: references.json\n---\n{text}\n"),
        )
    };
    let get = || {
        collect(
            &db,
            project,
            Style::default(),
            std::slice::from_ref(&chapter),
            false,
        )
    };
    put("[@alpha, p. 45]")?;
    let base = get()?;
    let original = std::fs::read(&target)?;

    put("[@alpha, p. 99]")?;
    let changed = get()?;
    assert!(changed.compare(&base).contains(label("record-sites")));
    put("[@missing]")?;
    assert_eq!(get(), Err("record-unresolved"));
    put("[@alpha, p. 45]")?;
    let old = SqliteStore::read_selection(&db, &[id])?.remove(0);
    let mut edited = old.bibliography.clone();
    edited.title = "Unpublished title".into();
    lib.edit(&old, &edited)?;

    assert_eq!(get(), Err("record-drift"));
    assert_eq!(std::fs::read(&target)?, original);
    Ok(())
}
