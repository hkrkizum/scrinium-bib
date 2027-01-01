use super::*;
use reference_application::ReferenceStore;
use reference_domain::{Bibliography, CitationKey, ReferenceKind};
use crate::services::operations::fixtures::{AttachmentMode, AttachmentRole, SqliteStore};
use std::fs;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn index_check_needs_no_work_and_never_recreates_the_database() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    assert!(check_index(&db).is_err());
    assert!(!db.exists());
    SqliteStore::open(&db)?;
    assert!(!check_index(&db)?);
    Ok(())
}

#[test]
fn startup_adopts_legacy_but_never_replaces_missing_remembered_libraries() -> TestResult {
    let dir = tempfile::tempdir()?;
    let legacy = dir.path().join("local").join("scrinium.sqlite3");
    let missing = dir.path().join("lost.sqlite3");
    assert_eq!(automatic(true, &[], &legacy), None);
    assert!(!legacy.exists());
    fs::create_dir(dir.path().join("local"))?;
    drop(SqliteStore::open(&legacy)?);
    assert_eq!(automatic(true, &[], &legacy), Some(legacy.clone()));
    assert_eq!(automatic(false, &[], &legacy), None);
    assert_eq!(
        automatic(false, std::slice::from_ref(&legacy), &legacy),
        None
    );
    let recent = [missing.clone(), legacy.clone()];
    let requested = automatic(true, &recent, &legacy).ok_or("no requested library")?;
    assert_eq!(requested, missing);
    assert!(existing(&requested).is_err());
    assert!(!missing.exists());
    assert_eq!(existing(&legacy)?, legacy);
    Ok(())
}

#[test]
fn new_library_is_exclusive_and_open_cannot_initialize_a_foreign_file() -> TestResult {
    let root = tempfile::tempdir()?;
    let target = root.path().join("papers.sqlite3");
    fs::write(&target, b"")?;
    assert!(existing(&target).is_err());
    assert!(create(&target).is_err());
    assert!(fs::read(&target)?.is_empty());
    let other = root.path().join("user.txt");
    fs::write(&other, b"untouched")?;
    assert!(existing(&other).is_err());
    assert!(create(&other).is_err());
    assert_eq!(fs::read(&other)?, b"untouched");
    for suffix in [
        "-wal",
        "-shm",
        "-journal",
        ".files",
        ".files.pending",
        ".list-settings",
        ".editor-settings",
        ".library.toml",
    ] {
        let db = root.path().join(format!("side{suffix}db"));
        fs::write(
            root.path().join(format!("side{suffix}db{suffix}")),
            "orphan",
        )?;
        assert!(create(&db).is_err());
        assert!(!db.exists());
    }
    fs::write(root.path().join("library.toml"), "version = 1")?;
    assert!(create(&root.path().join("library.sqlite3")).is_err());
    let fresh = root.path().join("fresh.sqlite3");
    assert_eq!(create(&fresh)?, fresh);
    assert!(create(&fresh).is_err());
    assert_eq!(existing(&fresh)?, fresh);
    Ok(())
}

#[test]
fn relocated_manuscript_retains_the_original_reference_and_view() -> TestResult {
    let root = tempfile::tempdir()?;
    let db = root.path().join("writing.sqlite3");
    let mut store = SqliteStore::open(&db)?;
    let key = CitationKey::new("study").ok_or("invalid key")?;
    let id = store
        .insert(
            &key,
            &Bibliography {
                kind: ReferenceKind::JournalArticle,
                title: "Orbit".into(),
                authors: vec![],
                year: Some(2025),
                doi: None,
                pmid: None,
                abstract_text: None,
                container_title: None,
                metadata: vec![],
            },
        )?
        .ok_or("key already used")?;
    let works = store.list()?;
    let name = "Reading";
    let paper = crate::ui::papers::Paper::capture(
        &works,
        &["45".into()],
        &Default::default(),
        "style-id",
        &"c".repeat(64),
        "",
        Some(crate::ui::saved_views::Origin::View(name.into())),
    )
    .ok_or("invalid paper")?;
    crate::config::update_library(&db, |cfg| {
        cfg.papers.insert("Article".into(), paper.clone());
        cfg.views
            .insert(name.into(), crate::ui::saved_views::test_view());
        Ok(())
    })?;
    let dest = root.path().join("new-library");
    fs::create_dir(&dest)?;
    let path = relocate(&db, &dest)?.database;
    let saved = crate::config::library(&path)?;
    assert_eq!(saved.views[name], crate::ui::saved_views::test_view());
    assert_eq!(saved.papers["Article"], paper);
    let review = saved.papers["Article"].review(&path, Some(&[id]))?;
    assert_eq!(review.works, works);
    assert_eq!(review.pages, ["45"]);
    assert!(review.changed.is_empty());
    Ok(())
}

#[test]
fn relocate_verifies_copies_and_preserves_the_original_database() -> TestResult {
    let root = tempfile::tempdir()?;
    let db = root.path().join("original.sqlite3");
    let mut store = SqliteStore::open(&db)?;
    let key = CitationKey::new("study").ok_or("invalid key")?;
    let id = store
        .insert(
            &key,
            &Bibliography {
                kind: ReferenceKind::JournalArticle,
                title: "Cross-library".into(),
                authors: vec![],
                year: Some(2025),
                doi: None,
                pmid: None,
                abstract_text: None,
                container_title: None,
                metadata: vec![],
            },
        )?
        .ok_or("key already used")?;
    let pdf = root.path().join("paper.pdf");
    let bytes = b"%PDF-1.6\ntext\n%%EOF\n";
    fs::write(&pdf, bytes)?;
    let managed = store.attach(id, &pdf, AttachmentRole::Main, AttachmentMode::Managed)?;
    store.attach(id, &pdf, AttachmentRole::Other, AttachmentMode::External)?;
    fs::write(root.path().join("original.sqlite3.list-settings"), "layout")?;
    let settings = "key_template = \"{author}{year}\"";
    fs::write(root.path().join("original.sqlite3.library.toml"), settings)?;
    let target = root.path().join("destination");
    fs::create_dir(&target)?;
    let report = relocate(&db, &target)?;
    assert_eq!((report.works, report.managed, report.external), (1, 1, 1));
    assert_eq!(report.database, target.join("library.sqlite3"));
    assert!(!target.join("manifest.json").exists());
    assert_eq!(fs::read_to_string(target.join("library.toml"))?, settings);
    assert_eq!(
        fs::read_to_string(target.join("library.sqlite3.list-settings"))?,
        "layout"
    );
    let reopened = SqliteStore::open(&report.database)?;
    assert_eq!(reopened.list()?, store.list()?);
    let files = reopened.attachments(id)?;
    let copy = files
        .iter()
        .find(|f| f.mode == AttachmentMode::Managed)
        .ok_or("missing PDF")?;
    assert!(copy.path.starts_with(&target));
    assert_eq!(fs::read(&copy.path)?, bytes);
    assert_eq!(fs::read(&managed.path)?, bytes);
    assert!(files.iter().any(|f| f.path == pdf));
    assert!(relocate(&db, &target).is_err());
    let backup = store.backup_to(root.path().join("snapshot"))?;
    assert!(existing(&backup.database).is_err());
    fs::write(&managed.path, b"damaged")?;
    let rejected = root.path().join("missing");
    assert!(relocate(&db, &rejected).is_err());
    assert!(!rejected.exists());
    assert_eq!(store.list()?.len(), 1);
    Ok(())
}

#[test]
fn competing_creators_cannot_replace_the_published_library() -> TestResult {
    let root = tempfile::tempdir()?;
    let db = root.path().join("new folder").join("shared.sqlite3");
    let started = std::sync::Barrier::new(2);
    let run = || {
        started.wait();
        create(&db)
    };
    let (a, b) = std::thread::scope(|scope| {
        let other = scope.spawn(run);
        (run(), other.join())
    });
    assert_ne!(a.is_ok(), b.map_err(|_| "creator failed")?.is_ok());
    assert_eq!(existing(&db)?, db);
    Ok(())
}

#[test]
fn only_one_idle_parent_can_switch_libraries() {
    assert!(switch_allowed(1, true));
    assert!(!switch_allowed(0, true));
    assert!(!switch_allowed(2, true));
    assert!(!switch_allowed(1, false));
}

#[test]
fn explicit_cli_paths_alone_allow_creation_when_missing() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("new.sqlite3");
    assert!(existing(&path).is_err());
    assert!(!path.exists());
    assert_eq!(explicit(&path)?, path);
    assert_eq!(existing(&path)?, path);
    assert_eq!(explicit(&path)?, path);
    Ok(())
}
