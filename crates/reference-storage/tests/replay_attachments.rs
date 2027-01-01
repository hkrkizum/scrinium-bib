use std::{collections::BTreeSet, fs, sync::atomic::AtomicBool};

use reference_import::Format;
use reference_storage::{
    AttachmentRole, SqliteStore, StorageError,
    transfer::{self, Action, Status},
};

#[test]
fn same_relative_pdf_path_after_consolidation_does_not_prove_matching_contents()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut store = SqliteStore::open(&db)?;
    let cancel = AtomicBool::new(false);
    let xml = dir.path().join("input.xml");
    let preview = |source: &str, root| {
        transfer::preview(
            &db,
            &xml,
            reference_import::parser(Format::EndNoteXml),
            source,
            root,
        )
    };
    let record = |title| {
        format!(
            r#"<xml><records><record>
        <rec-number>1</rec-number><ref-type name="Journal Article"/>
        <titles><title>{title}</title></titles>
        <electronic-resource-num>10.1000/shared</electronic-resource-num>
        <urls><pdf-urls><url>internal-pdf://1/a.pdf</url></pdf-urls></urls>
        </record></records></xml>"#
        )
    };
    let a = dir.path().join("A");
    let b = dir.path().join("B");
    fs::create_dir_all(a.join("1"))?;
    fs::create_dir_all(b.join("1"))?;
    let first = b"%PDF-1.7 file from library A";
    let second = b"%PDF-1.7 file from library B";
    fs::write(a.join("1/a.pdf"), first)?;
    fs::write(b.join("1/a.pdf"), second)?;
    fs::write(&xml, record("Study"))?;
    let initial = transfer::apply(
        &db,
        &preview("A", None)?,
        &[Action::Insert],
        &cancel,
        |_| {},
    )?;
    assert_eq!(
        (initial.attached, initial.missing, initial.mismatched),
        (0, 1, 0)
    );
    fs::write(&xml, record("Study revision"))?;
    transfer::apply(
        &db,
        &preview("B", Some(&b))?,
        &[Action::Separate],
        &cancel,
        |_| {},
    )?;
    let pair = store
        .duplicate_scan()?
        .next_pair(&mut store, &BTreeSet::new())?
        .ok_or("pair")?;
    let keep = pair.works()[0].id;
    store.merge_duplicate(&pair, keep)?;
    let original = store.attachments(keep)?;
    let managed = &original.first().ok_or("managed copy")?.path;
    fs::write(&xml, record("Study"))?;
    let replay = || -> Result<_, Box<dyn std::error::Error>> {
        let plan = preview("A", Some(&a))?;
        assert_eq!(plan.rows[0].status, Status::Existing);
        let result = transfer::apply(&db, &plan, &[Action::Keep], &cancel, |_| {})?;
        assert_eq!((result.matched, result.failed), (1, 0));
        Ok((result.attached, result.missing, result.mismatched))
    };
    assert!(matches!(
        store.import_attachment(keep, &a, "1/a.pdf", AttachmentRole::Main),
        Err(StorageError::AttachmentHashMismatch)
    ));
    assert_eq!(replay()?, (0, 1, 1));
    assert_eq!(transfer::history(&db)?[0].mismatched, 1);
    assert_eq!(fs::read(a.join("1/a.pdf"))?, first);
    assert_eq!(fs::read(b.join("1/a.pdf"))?, second);
    assert_eq!(fs::read(managed)?, second);
    assert_eq!(store.attachments(keep)?, original);
    fs::write(a.join("1/a.pdf"), second)?;
    assert_eq!(replay()?, (1, 0, 0));
    fs::write(managed, first)?;
    assert_eq!(replay()?, (0, 1, 1));
    assert_eq!(fs::read(managed)?, first);
    fs::remove_file(managed)?;
    fs::write(a.join("1/a.pdf"), first)?;
    assert_eq!(replay()?, (0, 1, 1));
    assert!(store.attachments(keep)?[0].missing);
    fs::write(a.join("1/a.pdf"), second)?;
    assert_eq!(replay()?, (1, 0, 0));
    let recovered = store.attachments(keep)?;
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].id, original[0].id);
    assert_eq!(fs::read(&recovered[0].path)?, second);
    Ok(())
}

#[test]
fn replay_after_partial_restore_requires_the_original_pdf_even_after_another_backup()
-> Result<(), Box<dyn std::error::Error>> {
    use reference_domain::ReferenceId;
    use reference_storage::RestoreOptions;

    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let db = root.join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let xml = root.join("input.xml");
    fs::write(
        &xml,
        r#"<xml><records><record>
        <rec-number>1</rec-number><ref-type name="Journal Article"/>
        <titles><title>Study</title></titles>
        <urls><pdf-urls><url>internal-pdf://paper.pdf</url></pdf-urls></urls>
        </record></records></xml>"#,
    )?;
    let pdf = root.join("paper.pdf");
    let original = b"%PDF-1.7 original";
    fs::write(&pdf, original)?;
    let apply = |path: &std::path::Path, action| -> Result<_, Box<dyn std::error::Error>> {
        let plan = transfer::preview(
            path,
            &xml,
            reference_import::parser(Format::EndNoteXml),
            "A",
            Some(root),
        )?;
        assert_eq!(
            plan.rows[0].status,
            if action == Action::Insert {
                Status::New
            } else {
                Status::Existing
            }
        );
        let result = transfer::apply(path, &plan, &[action], &AtomicBool::new(false), |_| {})?;
        Ok((result.attached, result.missing, result.mismatched))
    };
    assert_eq!(apply(&db, Action::Insert)?, (1, 0, 0));
    let work = ReferenceId(1);
    let before = &store.attachments(work)?[0];
    let full = root.join("full");
    store.full_backup(&full, false, |_, _| {})?;
    let auto = root.join("automatic");
    store.automatic_backup(&auto)?;
    fs::remove_file(&before.path)?;
    let partial = RestoreOptions {
        allow_partial: true,
        ..Default::default()
    };
    let dest = root.join("first");
    let restored = SqliteStore::restore_snapshot(&auto, &dest, &partial)?;
    fs::write(&pdf, b"%PDF-1.7 unrelated")?;
    assert_eq!(apply(&restored.database, Action::Keep)?, (0, 1, 1));
    let mut first = SqliteStore::open_existing(&restored.database)?;
    assert!(matches!(
        first.import_attachment(work, root, "paper.pdf", AttachmentRole::Main),
        Err(StorageError::AttachmentHashMismatch)
    ));
    let file = &first.attachments(work)?[0];
    assert!(file.missing && file.path.as_os_str().is_empty());
    assert_eq!(file.sha256, before.sha256);
    assert_eq!(first.review_backup()?.missing()[0].sha256, before.sha256);
    let snapshot = root.join("partial");
    first.full_backup(&snapshot, true, |_, _| {})?;
    assert_eq!(SqliteStore::verify_backup(&snapshot)?.missing, 1);
    let second = SqliteStore::restore_snapshot(&snapshot, &root.join("second"), &partial)?;
    assert_eq!(apply(&second.database, Action::Keep)?, (0, 1, 1));
    fs::remove_file(&pdf)?;
    assert_eq!(apply(&second.database, Action::Keep)?, (0, 1, 0));
    fs::write(&pdf, original)?;
    assert_eq!(apply(&second.database, Action::Keep)?, (1, 0, 0));
    let reopened = SqliteStore::open_existing(second.database)?;
    let recovered = &reopened.attachments(work)?[0];
    assert_eq!(recovered.id, before.id);
    assert_eq!(fs::read(&recovered.path)?, original);
    assert_eq!(reopened.full_backup_preflight()?.missing, 0);

    // A later rescue archive can supply the bytes even without a live path.
    let rescue = RestoreOptions {
        rescue: Some(full),
        ..Default::default()
    };
    let all = SqliteStore::restore_snapshot(&snapshot, &root.join("all"), &rescue)?;
    assert_eq!((all.missing, all.managed), (0, 1));
    assert_eq!(
        fs::read(&SqliteStore::open_existing(all.database)?.attachments(work)?[0].path)?,
        original
    );
    Ok(())
}

#[test]
fn approved_pdf_bytes_and_positions_must_match_before_starting_a_batch()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library.sqlite3");
    drop(SqliteStore::open(&db)?);
    let file = root.join("source.ris");
    let a = root.join("a.pdf");
    let b = root.join("b.pdf");
    let cancel = AtomicBool::new(false);
    fs::write(
        &file,
        "TY  - JOUR\nTI  - Article\nL1  - a.pdf\nL1  - b.pdf\nER  -\n",
    )?;
    fs::write(&a, b"%PDF-1.7 A")?;
    let preview = || {
        transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            "source",
            Some(root),
        )
    };
    let plan = preview()?;
    let apply = |plan| transfer::apply(&db, plan, &[Action::Insert], &cancel, |_| {});
    fs::write(&a, b"%PDF-1.7 B")?;
    assert!(apply(&plan).is_err_and(|e| e.is_stale_import()));
    fs::rename(&a, &b)?;
    assert_eq!(preview()?.rows[0].missing, plan.rows[0].missing);
    assert!(apply(&plan).is_err_and(|e| e.is_stale_import()));
    assert!(transfer::history(&db)?.is_empty());
    assert!(!root.join("library.sqlite3.files").exists());
    assert_eq!(apply(&preview()?)?.attached, 1);
    Ok(())
}

#[test]
fn changed_pdf_after_one_commit_cannot_be_published_or_silently_reassigned()
-> Result<(), Box<dyn std::error::Error>> {
    use reference_domain::ReferenceId;
    for originally_missing in [false, true] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let db = root.join("library.sqlite3");
        let store = SqliteStore::open(&db)?;
        let file = root.join("source.ris");
        let paper = root.join("paper.pdf");
        fs::write(
            &file,
            "TY  - JOUR\nTI  - A\nER  -\nTY  - JOUR\nTI  - B\nL1  - paper.pdf\nER  -\n",
        )?;
        if !originally_missing {
            fs::write(&paper, b"%PDF-1.7 A")?;
        }
        let cancel = AtomicBool::new(false);
        let plan = transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            "source",
            Some(root),
        )?;
        let result = transfer::apply(&db, &plan, &[Action::Insert; 2], &cancel, |done| {
            if done == 1 {
                assert!(fs::write(&paper, b"%PDF-1.7 B").is_ok());
            }
        });
        assert!(result.is_err_and(|e| e.is_stale_import()));
        assert!(store.attachments(ReferenceId(2))?.is_empty());
        let summary = &transfer::history(&db)?[0];
        assert!(summary.stopped);
        assert_eq!((summary.attached, summary.missing), (0, 1));
        let next = transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            "source",
            Some(root),
        )?
        .resume(summary.batch)?;
        assert_eq!(
            transfer::apply(&db, &next, &[Action::Keep], &cancel, |_| {})?.attached,
            1
        );
        assert_eq!(
            fs::read(&store.attachments(ReferenceId(2))?[0].path)?,
            b"%PDF-1.7 B"
        );
    }
    Ok(())
}

#[test]
fn reordered_pdf_paths_reuse_the_same_managed_files_and_preserve_roles()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let file = root.join("pair.ris");
    let run = |a, b, action| -> Result<_, Box<dyn std::error::Error>> {
        fs::write(
            &file,
            format!("TY  - JOUR\nID  - 42\nTI  - Study\nL1  - {a}.pdf\nL1  - {b}.pdf\nER  -\n"),
        )?;
        let plan = transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            "RIS",
            Some(root),
        )?;
        Ok(transfer::apply(
            &db,
            &plan,
            &[action],
            &AtomicBool::new(false),
            |_| {},
        )?)
    };
    fs::write(root.join("a.pdf"), b"%PDF-1.7 A")?;
    fs::write(root.join("b.pdf"), b"%PDF-1.7 B")?;
    let work = reference_domain::ReferenceId(1);
    run("a", "b", Action::Insert)?;
    let initial = store.attachments(work)?;
    assert_eq!(initial.len(), 2);
    for (a, b) in [("b", "a"), ("a", "b")] {
        let result = run(a, b, Action::Keep)?;
        assert_eq!(
            (result.attached, result.missing, result.mismatched),
            (2, 0, 0)
        );
        assert_eq!(store.attachments(work)?, initial);
    }
    fs::write(root.join("a.pdf"), b"%PDF-1.7 replacement")?;
    let result = run("b", "a", Action::Keep)?;
    assert_eq!(
        (result.attached, result.missing, result.mismatched),
        (1, 1, 1)
    );
    assert_eq!(store.attachments(work)?, initial);
    Ok(())
}
