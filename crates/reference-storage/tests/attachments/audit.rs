use super::*;
use reference_storage::{AttachmentHealth as Health, AttachmentMatch as Match};

#[test]
fn explicit_audit_reads_bytes_without_writing_and_keeps_unresolved_distinct() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library.sqlite3");
    assert!(SqliteStore::audit_attachments(&db, None).is_err());
    assert!(!db.exists());
    let (mut store, work) = seeded(&db)?;
    let pdf = root.join("paper.pdf");
    fs::write(&pdf, PDF)?;
    let original = store.attach(work, &pdf, Role::Main, Mode::Managed)?;
    let changed = store.attach(work, &pdf, Role::Supplement, Mode::Managed)?;
    let external = store.attach(work, &pdf, Role::Other, Mode::External)?;
    let unresolved = store.import_attachment(work, root, "absent.pdf", Role::Other)?;
    fs::write(&changed.path, b"%PDF-1.7 edited")?;
    fs::remove_file(pdf)?;
    let writer = Connection::open(&db)?;
    writer.execute_batch("BEGIN IMMEDIATE")?;
    let before = fs::read(&db)?;
    let audit = SqliteStore::audit_attachments(&db, None)?;
    assert_eq!(fs::read(&db)?, before);
    writer.execute_batch("ROLLBACK")?;
    assert!(audit.checked_at() > 0);
    assert_eq!(audit.repairable(), 0);
    let states: Vec<_> = audit.rows().iter().map(|(_, status, _)| *status).collect();
    assert_eq!(
        states,
        [
            Health::Verified,
            Health::Changed,
            Health::Unavailable,
            Health::Unresolved
        ]
    );
    assert_eq!(audit.rows()[0].0.file, original);
    assert_eq!(audit.rows()[1].0.file, changed);
    assert_eq!(audit.rows()[2].0.file.id, external.id);
    assert_eq!(audit.rows()[3].0.file, unresolved);
    assert!(store.repair_external_links(&audit).is_err());
    Ok(())
}

#[test]
fn repair_only_unique_exact_matches_and_never_managed_or_trashed_files() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let (mut store, work) = seeded(&db)?;
    let root = dir.path().join("new");
    fs::create_dir_all(root.join("folder"))?;
    let pdf = dir.path().join("paper.pdf");
    fs::write(&pdf, PDF)?;
    let link = store.attach(work, &pdf, Role::Main, Mode::External)?;
    let managed = store.attach(work, &pdf, Role::Other, Mode::Managed)?;
    let another = store.attach(work, &pdf, Role::Supplement, Mode::External)?;
    let moved = root.join("folder/renamed.PDF");
    fs::rename(&pdf, &moved)?;
    fs::remove_file(&managed.path)?;
    fs::write(root.join("paper.pdf"), b"%PDF-1.7 different")?;
    let preview = SqliteStore::audit_attachments(&db, Some(&root))?;
    assert_eq!(preview.repairable(), 2);
    assert_eq!(preview.rows()[0].2, Match::Unique(moved.clone()));
    assert!(store.attachments(work)?.iter().all(|a| a.missing));
    let extra = root.join("also.pdf");
    fs::write(&extra, PDF)?;
    assert!(store.repair_external_links(&preview).is_err());
    let duplicate = SqliteStore::audit_attachments(&db, Some(&root))?;
    assert_eq!(duplicate.rows()[0].2, Match::Ambiguous);
    assert_eq!(duplicate.repairable(), 0);
    fs::remove_file(&extra)?;
    fs::write(&moved, b"%PDF-1.6 changed")?;
    assert!(store.repair_external_links(&preview).is_err());
    fs::write(&moved, PDF)?;
    store.move_to_trash(&[work])?;
    assert!(store.repair_external_links(&preview).is_err());
    assert_eq!(
        SqliteStore::audit_attachments(&db, Some(&root))?.repairable(),
        0
    );
    store.restore(&[TrashEntry {
        id: 1,
        work_id: work,
    }])?;
    assert_eq!(store.repair_external_links(&preview)?, 2);
    assert!(store.repair_external_links(&preview).is_err());
    let updated = store.attachments(work)?;
    for (item, old) in [(&updated[0], link), (&updated[2], another)] {
        assert_eq!(item.id, old.id);
        assert_eq!(item.mode, Mode::External);
        assert_eq!(item.sha256, old.sha256);
        assert_eq!(item.path, moved);
    }
    assert!(updated[1].missing);
    assert_eq!(fs::read(moved)?, PDF);
    Ok(())
}

#[test]
fn a_stale_second_row_rolls_back_every_link_and_unsafe_roots_are_refused() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("db.sqlite");
    let (mut store, work) = seeded(&db)?;
    let source = dir.path().join("paper.pdf");
    fs::write(&source, PDF)?;
    let first = store.attach(work, &source, Role::Main, Mode::External)?;
    let second = store.attach(work, &source, Role::Other, Mode::External)?;
    let copy = store.attach(work, &source, Role::Main, Mode::Managed)?;
    let root = dir.path().join("moved");
    fs::create_dir(&root)?;
    let path = root.join("renamed.pdf");
    fs::rename(&source, &path)?;
    assert!(SqliteStore::audit_attachments(&db, copy.path.parent()).is_err());
    let parent = SqliteStore::audit_attachments(&db, Some(dir.path()))?;
    assert_eq!(parent.repairable(), 2);
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let redirected = dir.path().join("redirected");
        symlink(&root, &redirected)?;
        assert!(SqliteStore::audit_attachments(&db, Some(&redirected)).is_err());
        symlink(&copy.path, root.join("alias.pdf"))?;
        symlink(dir.path(), root.join("cycle"))?;
    }
    let preview = SqliteStore::audit_attachments(&db, Some(&root))?;
    assert_eq!(preview.repairable(), 2);
    let other = dir.path().join("other.pdf");
    fs::write(&other, b"%PDF-1.7 second")?;
    let mut writer = SqliteStore::open_existing(&db)?;
    let displayed = writer.attachments(work)?.remove(1);
    assert_eq!(displayed.id, second.id);
    let plan = writer.review_relink(&displayed, &other)?;
    assert!(plan.requires_confirmation());
    let revised = writer.relink_reviewed(&plan)?;
    assert!(store.repair_external_links(&preview).is_err());
    let items = store.attachments(work)?;
    assert_eq!(items[0].path, first.path);
    assert!(items[0].missing);
    assert_eq!(items[1], revised);
    assert_eq!(items[2], copy);
    Ok(())
}
