use super::*;
use crate::services::backups::{
    history::{History, Trigger},
    now,
};
use reference_storage::SqliteStore;
use std::path::PathBuf;

type TestResult = Result<(), Box<dyn std::error::Error>>;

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
fn fresh_activity_restarts_the_idle_period_and_a_retry_does_not_consume_the_day() {
    let mut app = AppConfig::default();
    app.backup.idle_minutes = 2;
    let mut schedule = Schedule::default();
    let input = Instant::now();
    let due = input + Duration::from_secs(120);
    let failed = Completion {
        day: 0,
        input,
        result: Err(Failure::Unavailable),
    };
    let (status, notice) = schedule.finish(failed, due);
    assert!(matches!(notice, Some(Err(Failure::Unavailable))));
    assert_eq!(status, IdleStatus::Retry(due + Duration::from_secs(60)));
    let fresh = due + Duration::from_secs(1);
    let (status, request) = schedule.poll(&app, fresh, fresh, 0, None);
    assert_eq!(status, IdleStatus::Retry(fresh + Duration::from_secs(120)));
    assert!(request.is_none());
    let retried = fresh + Duration::from_secs(120);
    let (_, request) = schedule.poll(&app, fresh, retried, 0, None);
    assert!(request.is_some_and(|job| job.reminder));
    let success = Completion {
        day: 0,
        input: fresh,
        result: Ok(Some(Coverage::between(
            &reference_storage::BackupStats::default(),
            None,
        ))),
    };
    let (status, notice) = schedule.finish(success, retried);
    assert!(matches!(notice, Some(Ok(_))));
    assert_eq!(status, IdleStatus::Waiting);
    let later = retried + Duration::from_secs(120);
    assert!(schedule.poll(&app, retried, later, 1, None).1.is_none());
    assert!(schedule.poll(&app, retried, later, 86400, None).1.is_some());
}
