use super::*;
use crate::services::operations::fixtures::SqliteStore;
use crate::ui::files::tests::{TestResult, seed_missing};

#[test]
fn stale_consent_shows_the_changed_ids_and_requires_fresh_confirmation() -> TestResult {
    use crate::services::operations::fixtures::{AttachmentMode, AttachmentRole};
    use crate::ui::files::tests::seed_work;
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let db = root.join("library.sqlite3");
    let id = seed_work(&db)?;
    let a = root.join("a.pdf");
    let b = root.join("b.pdf");
    std::fs::write(&a, b"%PDF-1.7 twins")?;
    std::fs::write(&b, b"%PDF-1.7 twins")?;
    let mut store = SqliteStore::open_existing(&db)?;
    store.attach(id, &a, AttachmentRole::Main, AttachmentMode::External)?;
    store.attach(id, &b, AttachmentRole::Other, AttachmentMode::External)?;
    std::fs::remove_file(&a)?;
    let target = root.join("full");
    let before = Plan {
        target: target.clone(),
        mode: Mode::Backup { zip: true },
    }
    .check(&db)?;
    std::fs::rename(&b, &a)?;
    assert!(before.execute(&db, true, |_, _| {}).is_err());
    assert!(!target.exists() && !target.with_added_extension("zip").exists());
    let plan::Confirmation::Changed(fresh) = before.confirm(&db, |_, _| {})? else {
        return Err("must renew consent".into());
    };
    assert!(!target.exists() && !target.with_added_extension("zip").exists());
    assert!(fresh.changes.contains("a.pdf"));
    assert!(fresh.changes.contains("b.pdf"));
    assert!(!fresh.changes.contains(root.to_string_lossy().as_ref()));
    assert!(fresh.recheck(&db).is_none());
    let result = fresh.execute(&db, true, |_, _| {})?;
    assert!(result.message.contains(text("partial-saved")));
    Ok(())
}

#[test]
fn preflight_detects_missing_and_requires_specific_partial_permission() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    seed_missing(&db, dir.path())?;
    let target = dir.path().join("copy");
    let plan = Plan {
        target: target.clone(),
        mode: Mode::Backup { zip: true },
    };
    let preview = plan.check(&db)?;
    assert_eq!(preview.review().stats().missing, 1);
    assert!(preview.execute(&db, false, |_, _| {}).is_err());
    assert!(!target.exists());
    let result = preview.execute(&db, true, |_, _| {})?;
    assert!(result.message.contains(text("partial-saved")));
    assert!(dir.path().join("copy.zip").is_file());
    assert!(SqliteStore::verify_backup(&target)?.partial);
    let restored = dir.path().join("new");
    let recovery = Plan {
        target: restored.clone(),
        mode: Mode::Restore {
            source: target,
            options: RestoreInput::default(),
        },
    }
    .check(&db)?;
    assert_eq!(recovery.review().stats().missing, 1);
    assert!(recovery.execute(&db, false, |_, _| {}).is_err());
    assert!(!restored.exists());
    let restored_report = recovery.execute(&db, true, |_, _| {})?;
    assert!(restored_report.message.contains(text("partial-restored")));
    assert!(restored.join("library.sqlite3").is_file());
    Ok(())
}

#[test]
fn destinations_must_not_replace_existing_work_or_be_inside_the_source() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    SqliteStore::open(&db)?;
    let target = dir.path().join("copy");
    let plan = Plan {
        target: target.clone(),
        mode: Mode::Backup { zip: true },
    };
    std::fs::write(dir.path().join("copy.zip"), b"user data")?;
    assert!(plan.check(&db).is_err());
    let preview = Plan {
        target: target.clone(),
        mode: Mode::Backup { zip: false },
    }
    .check(&db)?;
    SqliteStore::open(&db)?.full_backup(&target, false, |_, _| {})?;
    assert!(preview.plan().check(&db).is_err());
    let nested = Plan {
        target: target.join("later"),
        mode: Mode::Backup { zip: false },
    };
    assert!(nested.check(&db).is_err());
    let restore = Plan {
        target: target.join("restored"),
        mode: Mode::Restore {
            source: target.clone(),
            options: RestoreInput::default(),
        },
    };
    assert!(restore.check(&db).is_err());
    assert_eq!(std::fs::read(dir.path().join("copy.zip"))?, b"user data");
    assert!(!SqliteStore::verify_backup(&target)?.automatic);
    Ok(())
}

#[test]
fn restoring_uses_the_selected_original_database_as_a_pdf_source() -> TestResult {
    use crate::ui::files::{Action, run, tests::seed_work};
    let dir = tempfile::tempdir()?;
    let live = dir.path().join("original.sqlite3");
    let current = dir.path().join("library.sqlite3");
    SqliteStore::open(&current)?;
    let id = seed_work(&live)?;
    let pdf = dir.path().join("original.pdf");
    std::fs::write(&pdf, b"%PDF-1.7 test")?;
    run(&live, Some(id), Action::AttachPdf(pdf))?;
    let source = dir.path().join("auto");
    SqliteStore::open_existing(&live)?.automatic_backup(&source)?;
    std::fs::rename(&live, dir.path().join("missing-db"))?;
    for (selected, missing) in [("", 1), (live.to_str().ok_or("path")?, 0)] {
        let options = RestoreInput {
            library: Some(original_path(&current, selected).ok_or("original")?),
            ..Default::default()
        };
        let preview = Plan {
            target: dir.path().join("restored"),
            mode: Mode::Restore {
                source: source.clone(),
                options,
            },
        }
        .check(&current)?;
        assert_eq!(preview.review().stats().missing, missing);
    }
    assert!(original_path(&current, "../other.sqlite3").is_none());
    assert!(!live.exists());
    Ok(())
}
