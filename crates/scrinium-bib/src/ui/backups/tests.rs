use super::*;
use crate::services::operations::fixtures::{BackupStats, StorageError};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn explicit_verification_remembers_corruption_and_requires_a_new_check() -> TestResult {
    use self::history::Integrity;
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let receipts = dir.path().join("history");
    let full = dir.path().join("manual");
    let log = History::open(&db, &receipts)?;
    assert!(log.verify_latest(100)?.is_none());
    assert!(
        log.status(&store.backup_preflight()?, None)?
            .full_path
            .is_none()
    );
    store.full_backup(&full, false, |_, _| {})?;
    let stats = SqliteStore::verify_backup(&full)?;
    log.record_full(&full, &stats)?;
    assert_eq!(
        log.verify_latest(110)?.map(|v| v.result),
        Some(Integrity::Verified)
    );
    let file = full.join("README.html");
    let original = std::fs::read(&file)?;
    std::fs::write(&file, b"damaged")?;
    assert_eq!(
        log.verify_latest(120)?.map(|v| v.result),
        Some(Integrity::Invalid)
    );
    drop(log);
    let log = History::open(&db, &receipts)?;
    let status = log.status(&stats, None)?;
    assert!(!status.available);
    // Keep the recorded location for recovery even if the copy is offline or
    // damaged. A visible location is not a guarantee that the PDF is safe.
    assert_eq!(status.full_path.as_ref(), Some(&full));
    assert_eq!(status.last_check.map(|v| v.checked), Some(120));
    assert_eq!(status.last_full, Some(stats.created));
    std::fs::write(file, original)?;
    assert!(!log.status(&stats, None)?.available);
    assert_eq!(
        log.verify_latest(130)?.map(|v| v.result),
        Some(Integrity::Verified)
    );
    assert!(log.status(&stats, None)?.available);
    std::fs::rename(&full, dir.path().join("offline"))?;
    assert_eq!(
        log.verify_latest(140)?.map(|v| v.result),
        Some(Integrity::Unavailable)
    );
    let offline = log.status(&stats, None)?;
    assert!(!offline.available);
    assert_eq!(offline.full_path.as_ref(), Some(&full));
    Ok(())
}

#[test]
fn an_event_can_protect_a_same_day_edit_but_idle_does_not_duplicate_it() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let config = BackupConfig {
        directory: dir.path().to_path_buf(),
        ..Default::default()
    };
    let history = History::open(&db, &dir.path().join("history"))?;
    let now = now();
    let first = history
        .automatic(&store, &config, Trigger::Idle, now)?
        .ok_or("first")?;
    assert_eq!(first.parent(), history.automatic_root(&config).as_deref());
    assert!(history.automatic_root(&BackupConfig::default()).is_none());
    assert!(SqliteStore::verify_backup(&first)?.automatic);
    assert_eq!(
        history.automatic(&store, &config, Trigger::Idle, now + 86400)?,
        None
    );
    assert_eq!(
        history.automatic(&store, &config, Trigger::Change, now)?,
        None
    );
    std::fs::write(dir.path().join("library.toml"), b"version = 1")?;
    assert_eq!(
        history.automatic(&store, &config, Trigger::Idle, now)?,
        None
    );
    let restored = history
        .automatic(&store, &config, Trigger::Restore, now)?
        .ok_or("restore")?;
    assert!(first.exists());
    assert!(restored.exists());
    std::fs::write(dir.path().join("library.toml"), b"version = 2")?;
    let second = history
        .automatic(&store, &config, Trigger::Change, now)?
        .ok_or("second")?;
    assert_ne!(first, second);
    assert!(second.exists());
    // Reusing this idle copy before a change promoted it to a recovery point.
    assert!(first.exists());
    assert_eq!(
        history
            .status(&store.backup_preflight()?, Some(&config))?
            .checkpoints,
        3
    );
    Ok(())
}

#[test]
fn unrecorded_changed_and_manual_copies_are_never_pruned() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let config = BackupConfig {
        directory: dir.path().to_path_buf(),
        daily: 1,
        weekly: 0,
        monthly: 0,
        ..Default::default()
    };
    let history = History::open(&db, &dir.path().join("history"))?;
    let first = history
        .automatic(&store, &config, Trigger::Idle, now())?
        .ok_or("first")?;
    let root = first.parent().ok_or("missing parent")?;
    let other = root.join("auto-123");
    store.automatic_backup(&other)?;
    let full = root.join("auto-124");
    store.full_backup(&full, false, |_, _| {})?;
    std::fs::write(first.join("extra"), b"user data")?;
    std::fs::write(dir.path().join("library.toml"), b"version = 1")?;
    history
        .automatic(&store, &config, Trigger::Change, now())?
        .ok_or("second")?;
    assert!(first.join("extra").is_file());
    assert!(SqliteStore::verify_backup(&other)?.automatic);
    assert!(!SqliteStore::verify_backup(&full)?.automatic);
    Ok(())
}

#[cfg(unix)]
#[test]
fn redirects_of_the_automatic_directory_are_refused() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let config = BackupConfig {
        directory: dir.path().to_owned(),
        ..Default::default()
    };
    let history = History::open(&db, &dir.path().join("history"))?;
    let first = history
        .automatic(&store, &config, Trigger::Change, now())?
        .ok_or("first")?;
    let root = first.parent().ok_or("missing parent")?;
    let saved = dir.path().join("keep");
    std::fs::rename(root, &saved)?;
    std::os::unix::fs::symlink(&saved, root)?;
    std::fs::write(dir.path().join("library.toml"), b"version = 1")?;
    assert!(
        history
            .automatic(&store, &config, Trigger::Change, now())
            .is_err()
    );
    assert!(first.join("manifest.json").is_file());
    Ok(())
}

#[test]
fn full_backup_reminders_use_pdf_content_including_missing_references() {
    let prefs = BackupConfig {
        unprotected_pdf_count: 3,
        unprotected_size_mb: 1,
        days_since_full_backup: 2,
        ..Default::default()
    };
    let current = BackupStats {
        works: 1,
        managed: 3,
        external: 1,
        missing: 1,
        pdf_hashes: vec!["a".into(), "b".into(), "a".into()],
        pdf_sizes: vec![512, 600, 512],
        ..Default::default()
    };
    let full = BackupStats {
        created: 100,
        pdf_hashes: vec!["a".into()],
        ..Default::default()
    };
    let status = Coverage::between(&current, Some(&full));
    assert_eq!((status.count, status.bytes), (2, 600));
    assert!(!status.remind(&prefs, 100 + 86400));
    assert!(status.remind(&prefs, 100 + 2 * 86400));
    assert!(Coverage::between(&current, None).remind(&prefs, 100));
    let full = BackupStats {
        partial: true,
        ..full
    };
    assert_eq!(Coverage::between(&current, Some(&full)).count, 4);
}

#[test]
fn idle_timer_skips_work_without_missing_the_next_reminder_or_auto_backup() {
    let mut app = crate::config::AppConfig::default();
    app.backup.idle_minutes = 1;
    let due = Duration::from_secs(60);
    assert!(idle_request(&app, Duration::from_secs(59), false).is_none());
    assert_eq!(
        idle_request(&app, due, false),
        Some((app.backup.clone(), true))
    );
    assert!(idle_request(&app, due, true).is_none());
    app.notifications = false;
    assert!(idle_request(&app, due, false).is_none());
    app.backup.directory = PathBuf::from("backups");
    assert_eq!(
        idle_request(&app, due, true),
        Some((app.backup.clone(), false))
    );
}

#[test]
fn reused_database_name_does_not_suppress_idle_backup_or_prune_another_library() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let receipts = dir.path().join("history");
    let prefs = BackupConfig {
        directory: dir.path().to_owned(),
        daily: 1,
        weekly: 0,
        monthly: 0,
        ..Default::default()
    };
    let before = SqliteStore::open(&db)?;
    let history = History::open(&db, &receipts)?;
    let first = history
        .automatic(&before, &prefs, Trigger::Change, now())?
        .ok_or("first")?;
    let manual = dir.path().join("manual");
    before.full_backup(&manual, false, |_, _| {})?;
    history.record_full(&manual, &SqliteStore::verify_backup(&manual)?)?;
    drop(before);
    drop(history);
    std::fs::rename(&db, dir.path().join("previous.db"))?;
    let after = SqliteStore::open(&db)?;
    let history = History::open(&db, &receipts)?;
    let idle = history
        .automatic(&after, &prefs, Trigger::Idle, now())?
        .ok_or("idle")?;
    assert_ne!(idle.parent(), first.parent());
    assert!(
        history
            .status(&after.backup_preflight()?, Some(&prefs))?
            .full_path
            .is_none()
    );
    std::fs::write(dir.path().join("library.toml"), b"version = 1")?;
    history
        .automatic(&after, &prefs, Trigger::Change, now())?
        .ok_or("change")?;
    assert!(!idle.exists());
    assert!(SqliteStore::verify_backup(&first)?.automatic);
    SqliteStore::restore_from(&first, dir.path().join("restored"))?;
    assert!(!SqliteStore::verify_backup(&manual)?.automatic);
    Ok(())
}

#[test]
fn verified_archive_is_not_proof_of_current_pdf_coverage() -> TestResult {
    use crate::services::operations::fixtures::{AttachmentMode, AttachmentRole};
    use reference_application::ReferenceStore;
    use reference_domain::CitationKey;
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut store = SqliteStore::open(&db)?;
    let draft = scrinium_model::form::Draft {
        key: "sample".into(),
        title: "Sample".into(),
        ..Default::default()
    };
    let (key, work) = draft.parse().map_err(|_| "draft")?;
    let id = store
        .insert(&CitationKey::new(key).ok_or("key")?, &work)?
        .ok_or("duplicate")?;
    let pdf = dir.path().join("paper.pdf");
    std::fs::write(&pdf, b"%PDF-1.7 A")?;
    let managed = store.attach(id, pdf, AttachmentRole::Main, AttachmentMode::Managed)?;
    let log = History::open(&db, &dir.path().join("history"))?;
    let full = dir.path().join("manual");
    store.full_backup(&full, false, |_, _| {})?;
    log.record_full(&full, &SqliteStore::verify_backup(&full)?)?;
    assert!(verify_current(&log, &db)?.1);
    std::fs::write(&managed.path, b"%PDF-1.7 B")?;
    let (message, protected) = verify_current(&log, &db)?;
    assert!(!protected);
    assert!(message.contains(word("verify-live-warning")));
    assert_eq!(
        log.status(&store.backup_preflight()?, None)?
            .last_check
            .map(|v| v.result),
        Some(Integrity::Verified)
    );
    let error = crate::services::worker::storage_failure(StorageError::AttachmentHashMismatch);
    assert_eq!(error.message("failed"), "recovery36-edited-pdf");
    Ok(())
}

#[test]
fn consecutive_changes_keep_three_distinct_restore_points_even_on_the_same_day() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let history = History::open(&db, &dir.path().join("history"))?;
    let prefs = BackupConfig {
        directory: dir.path().to_path_buf(),
        daily: 1,
        weekly: 0,
        monthly: 0,
        ..Default::default()
    };
    let mut paths = Vec::new();
    for i in 1..=4 {
        std::fs::write(dir.path().join("library.toml"), format!("version = {i}"))?;
        paths.push(
            history
                .automatic(&store, &prefs, Trigger::Change, now())?
                .ok_or("snapshot")?,
        );
    }
    assert!(!paths[0].exists());
    let status = history.status(&store.backup_preflight()?, Some(&prefs))?;
    assert_eq!(status.checkpoints, 3);
    assert!(status.checkpoint_bytes > 0);
    for (index, path) in paths.iter().enumerate().skip(1) {
        assert!(SqliteStore::verify_backup(path)?.automatic);
        let restore = dir.path().join(format!("restore-{index}"));
        SqliteStore::restore_from(path, &restore)?;
        assert_eq!(
            std::fs::read_to_string(restore.join("library.toml"))?,
            format!("version = {}", index + 1)
        );
    }
    Ok(())
}

#[test]
fn next_change_forecast_matches_cleanup_without_pruning_the_restore_source() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let history = History::open(&db, &dir.path().join("history"))?;
    let mut prefs = BackupConfig {
        directory: dir.path().to_path_buf(),
        daily: 1,
        weekly: 0,
        monthly: 0,
        ..Default::default()
    };
    let save = |i: usize,
                trigger|
     -> std::result::Result<std::path::PathBuf, Box<dyn std::error::Error>> {
        std::fs::write(dir.path().join("library.toml"), format!("version = {i}"))?;
        history
            .automatic(&store, &prefs, trigger, now())?
            .ok_or_else(|| "snapshot".into())
    };
    let first = save(1, Trigger::Change)?;
    save(2, Trigger::Change)?;
    save(3, Trigger::Change)?;
    let next = history.forecast(&prefs, now())?;
    let due: Vec<_> = next
        .iter()
        .filter(|item| item.rotates)
        .map(|item| &item.path)
        .collect();
    assert_eq!(due, [&first]);
    assert!(next.iter().all(|item| item.database_bytes > 0));
    assert!(
        history
            .forecast(&prefs, 0)?
            .iter()
            .all(|item| !item.rotates)
    );
    save(4, Trigger::Restore)?;
    assert!(first.is_dir());
    let forecast = history.forecast(&prefs, now())?;
    save(5, Trigger::Change)?;
    for item in forecast {
        assert_eq!(item.path.exists(), !item.rotates);
    }
    prefs.enabled = false;
    assert!(
        history
            .forecast(&prefs, now())?
            .iter()
            .all(|item| !item.rotates)
    );
    prefs.directory = dir.path().join("other");
    assert!(history.forecast(&prefs, now())?.is_empty());
    Ok(())
}

#[test]
fn same_day_rotation_after_legacy_restore_preserves_the_old_idle_copy() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let work = root.join("work");
    std::fs::create_dir(&work)?;
    let db = work.join("library.sqlite3");
    let receipts = root.join("history");
    let prefs = BackupConfig {
        directory: root.to_owned(),
        ..Default::default()
    };
    let time = now();
    let mut original = SqliteStore::open(&db)?;
    let prior = History::open(&db, &receipts)?
        .automatic(&original, &prefs, Trigger::Idle, time)?
        .ok_or("old idle snapshot")?;
    let archive = root.join("legacy");
    original.backup_to(&archive)?;
    drop(original);
    std::fs::rename(&work, root.join("prior"))?;
    SqliteStore::restore_from(&archive, &work)?;
    let restored = SqliteStore::open_existing(&db)?;
    std::fs::write(work.join("library.toml"), b"version = 1")?;
    let current = History::open(&db, &receipts)?
        .automatic(&restored, &prefs, Trigger::Change, time)?
        .ok_or("new change snapshot")?;
    assert_ne!(prior.parent(), current.parent());
    assert!(SqliteStore::verify_backup(&prior)?.automatic);
    assert!(SqliteStore::verify_backup(&current)?.automatic);
    Ok(())
}

#[test]
fn idle_retries_with_no_new_input_and_throttles_failure_toasts() {
    let mut timer = Schedule::default();
    let input = Instant::now();
    let now = input + Duration::from_secs(600);
    let retry = |seconds| now + Duration::from_secs(seconds);
    assert_eq!(timer.check(0, input, now, None), IdleStatus::Running);
    assert!(timer.failed(now));
    assert_eq!(
        timer.check(0, input, retry(59), None),
        IdleStatus::Retry(retry(60))
    );
    assert_eq!(timer.check(0, input, retry(60), None), IdleStatus::Running);
    assert!(!timer.failed(retry(60)));
    assert_eq!(
        timer.check(0, input, retry(179), None),
        IdleStatus::Retry(retry(180))
    );
    assert_eq!(timer.check(0, input, retry(180), None), IdleStatus::Running);
    timer.done(0, input);
    assert_eq!(timer.check(0, input, retry(181), None), IdleStatus::Waiting);
    assert_eq!(timer.check(1, input, retry(182), None), IdleStatus::Running);
    assert!(timer.failed(retry(182)));
    for _ in 0..100 {
        assert!(!timer.failed(now));
    }
    assert_eq!(
        timer.check(1, input, now, None),
        IdleStatus::Retry(retry(1800))
    );
}

#[test]
fn idle_defers_for_operations_but_a_reader_window_alone_never_blocks_it() {
    let mut timer = Schedule::default();
    let input = Instant::now();
    let now = input + Duration::from_secs(600);
    for op in [Blocker::Writing, Blocker::Import, Blocker::Restore] {
        assert_eq!(
            timer.check(0, input, now, Some(op)),
            IdleStatus::Deferred(op)
        );
    }
    assert_eq!(timer.check(0, input, now, None), IdleStatus::Running);
    timer.done(0, input);
    assert_eq!(timer.check(0, input, now, None), IdleStatus::Waiting);
    let fresh = now + Duration::from_secs(600);
    assert_eq!(timer.check(0, now, fresh, None), IdleStatus::Running);
}

#[test]
fn reconnected_drive_saves_once_even_if_there_was_no_new_input() -> TestResult {
    let temp = tempfile::tempdir()?;
    let db = temp.path().join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let history = History::open(&db, &temp.path().join("history"))?;
    let prefs = BackupConfig {
        directory: temp.path().join("removable"),
        ..Default::default()
    };
    let mut timer = Schedule::default();
    let input = Instant::now();
    let due = input + Duration::from_secs(600);
    let stamp = now();
    let day = stamp.div_euclid(86400);
    let save = || history.automatic(&store, &prefs, Trigger::Idle, stamp);
    assert_eq!(timer.check(day, input, due, None), IdleStatus::Running);
    assert!(save().is_err());
    assert!(timer.failed(due));
    std::fs::create_dir(&prefs.directory)?;
    let later = due + Duration::from_secs(60);
    assert_eq!(timer.check(day, input, later, None), IdleStatus::Running);
    let target = save()?.ok_or("missing retry generation")?;
    timer.done(day, input);
    assert_eq!(timer.check(day, input, later, None), IdleStatus::Waiting);
    assert_eq!(save()?, None);
    assert!(SqliteStore::verify_backup(&target)?.automatic);
    assert!(
        history
            .status(&store.backup_preflight()?, Some(&prefs))?
            .last_auto
            .is_some()
    );
    Ok(())
}

#[test]
fn automatic_root_cannot_be_created_inside_a_full_backup() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let full = tmp.path().join("complete");
    store.full_backup(&full, false, |_, _| {})?;
    let log = History::open(&db, &tmp.path().join("ledger"))?;
    let cfg = BackupConfig {
        directory: full.clone(),
        ..Default::default()
    };
    assert!(log.automatic(&store, &cfg, Trigger::Idle, now()).is_err());
    assert!(!log.automatic_root(&cfg).ok_or("missing root")?.exists());
    SqliteStore::verify_backup(&full)?;
    Ok(())
}

#[test]
fn switching_roots_preserves_receipts_even_after_promotion_and_reopen() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let ledger = tmp.path().join("ledger");
    let config = |name| BackupConfig {
        directory: tmp.path().join(name),
        ..Default::default()
    };
    let (a, b) = (config("a"), config("b"));
    std::fs::create_dir(&a.directory)?;
    std::fs::create_dir(&b.directory)?;
    let h = History::open(&db, &ledger)?;
    let first = h
        .automatic(&store, &a, Trigger::Idle, now())?
        .ok_or("first")?;
    let second = h
        .automatic(&store, &b, Trigger::Idle, now())?
        .ok_or("second")?;
    assert!(h.automatic(&store, &b, Trigger::Change, now())?.is_none());
    drop(h);
    let reopened = History::open(&db, &ledger)?;
    let stats = store.backup_preflight()?;
    assert_eq!(reopened.status(&stats, Some(&a))?.checkpoints, 0);
    assert_eq!(reopened.status(&stats, Some(&b))?.checkpoints, 1);
    for (prefs, path) in [(&a, first), (&b, second)] {
        let list = reopened.forecast(prefs, now())?;
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].path, path);
        assert!(SqliteStore::verify_backup(&path)?.automatic);
        assert!(
            reopened
                .automatic(&store, prefs, Trigger::Change, now())?
                .is_none()
        );
    }
    Ok(())
}

#[test]
fn clock_rollback_allows_one_changed_idle_copy_without_pruning_future_generations() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let prefs = BackupConfig {
        directory: tmp.path().to_path_buf(),
        daily: 1,
        weekly: 0,
        monthly: 0,
        ..Default::default()
    };
    let h = History::open(&db, &tmp.path().join("ledger"))?;
    let first = h
        .automatic(&store, &prefs, Trigger::Idle, now())?
        .ok_or("first")?;
    let today = SqliteStore::verify_backup(&first)?.created;
    let earlier = today - 3 * 86400;
    assert!(
        h.automatic(&store, &prefs, Trigger::Idle, earlier)?
            .is_none()
    );
    std::fs::write(tmp.path().join("library.toml"), b"version = 1")?;
    let next = h
        .automatic(&store, &prefs, Trigger::Idle, earlier)?
        .ok_or("rolled back")?;
    assert!(SqliteStore::verify_backup(&first)?.automatic);
    assert!(SqliteStore::verify_backup(&next)?.automatic);
    assert!(
        h.automatic(&store, &prefs, Trigger::Idle, earlier)?
            .is_none()
    );
    std::fs::write(tmp.path().join("library.toml"), b"version = 2")?;
    h.automatic(&store, &prefs, Trigger::Idle, today + 86400)?
        .ok_or("clock recovered")?;
    assert!(!first.exists() && !next.exists());
    Ok(())
}
