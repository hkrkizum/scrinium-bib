//! The library window owns one idle monitor. Snapshot and status I/O run
//! off the UI thread; the same on-disk receipt lock serializes event backups.
mod history;
mod rotation;
#[cfg(test)]
mod tests;

use std::{
    path::{Path, PathBuf},
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use gpui::{Context, Window};
use gpui_kit::component::WindowExt as _;
use reference_storage::{
    BackupReport, BackupReview, BackupStats, RestoreOptions, SqliteStore, StorageError,
};
use time::OffsetDateTime;

use self::history::{Coverage, History, Integrity, Trigger, Verification};
use crate::i18n::file_text as text;
use crate::ui::{
    LibraryView,
    config::{self, BackupConfig},
};

static ACTIVE: AtomicBool = AtomicBool::new(false);
static LAST_INPUT: LazyLock<Mutex<Instant>> = LazyLock::new(|| Mutex::new(Instant::now()));

pub(super) fn word(key: &'static str) -> &'static str {
    crate::i18n::backups(key).unwrap_or(key)
}

pub(super) fn busy() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

pub(super) fn activity() {
    if let Ok(mut last) = LAST_INPUT.lock() {
        *last = Instant::now();
    }
}

fn now() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

fn configured(prefs: &BackupConfig) -> bool {
    prefs.enabled && !prefs.directory.as_os_str().is_empty()
}

fn history(db: &Path) -> Result<History, StorageError> {
    History::open(db, &config::config_dir().join("backup-history"))
}

fn protect(db: &Path, prefs: &BackupConfig) -> Result<(), StorageError> {
    if configured(prefs) {
        let log = history(db)?;
        let store = SqliteStore::open_existing(db)?;
        log.automatic(&store, prefs, Trigger::Change, now())?;
    }
    Ok(())
}

pub(super) fn before_import(db: &Path, count: usize) -> Result<Operation, StorageError> {
    let guard = Operation::begin(&IMPORTS);
    let prefs = config::app()?.backup;
    if prefs.before_bulk_import && count >= prefs.bulk_import_threshold {
        protect(db, &prefs)?;
    }
    Ok(guard)
}

pub(super) fn before_change(db: &Path) -> Result<(), StorageError> {
    protect(db, &config::app()?.backup)
}

pub(super) fn restore(
    db: &Path,
    source: &Path,
    target: &Path,
    options: &RestoreOptions,
    review: &BackupReview,
) -> Result<BackupReport, StorageError> {
    let prefs = config::app()?.backup;
    if !configured(&prefs) {
        return SqliteStore::restore_reviewed(source, target, options, review);
    }
    let log = history(db)?;
    log.automatic(
        &SqliteStore::open_existing(db)?,
        &prefs,
        Trigger::Restore,
        now(),
    )?;
    // Keep the cross-process lock until the selected snapshot is no longer
    // needed. A concurrent event must not prune our source during recovery.
    SqliteStore::restore_reviewed(source, target, options, review)
}

pub(super) fn record_full(
    db: &Path,
    target: &Path,
    stats: &BackupStats,
) -> Result<(), StorageError> {
    history(db)?.record_full(target, stats)
}

fn date(created: Option<i64>) -> String {
    created
        .and_then(|stamp| OffsetDateTime::from_unix_timestamp(stamp).ok())
        .map(|dt| format!("{} {:02}:{:02} UTC", dt.date(), dt.hour(), dt.minute()))
        .unwrap_or_else(|| text("never").to_owned())
}

pub(super) fn size(bytes: u64) -> String {
    if bytes < 1_048_576 {
        format!("{} KiB", bytes.div_ceil(1024))
    } else {
        format!("{:.1} MiB", bytes as f64 / 1_048_576.0)
    }
}

fn coverage_text(status: &Coverage) -> String {
    format!(
        "{} {}{}  ({})",
        text("unprotected"),
        status.count,
        text("unit"),
        size(status.bytes)
    )
}

impl Verification {
    fn message(self) -> &'static str {
        word(match self.result {
            Integrity::Verified => "verify-valid",
            Integrity::Invalid => "verify-invalid",
            Integrity::Unavailable => "verify-unavailable",
        })
    }
}

pub(super) fn verify(db: &Path) -> Result<(String, bool), StorageError> {
    verify_current(&history(db)?, db)
}

// A valid archive may predate a local edit. Check present bytes only on
// explicit request; background reminders continue using metadata estimates.
fn verify_current(log: &History, db: &Path) -> Result<(String, bool), StorageError> {
    match log.verify_latest(now())? {
        None => Ok((word("verify-none").into(), false)),
        Some(v) if v.result == Integrity::Verified => {
            let current = SqliteStore::open_existing(db)?.full_backup_preflight()?;
            let coverage = log.status(&current, None)?;
            if !coverage.available || coverage.count != 0 {
                return Ok((
                    format!(
                        "{}  {} {}{}",
                        v.message(),
                        word("verify-live-warning"),
                        coverage.count,
                        text("unit")
                    ),
                    false,
                ));
            }
            Ok((format!("{}  {}", v.message(), word("verify-next")), true))
        }
        Some(v) => Ok((v.message().into(), false)),
    }
}

/// Local paths are visible in the wizard only. Keep them out of reminders.
pub(super) struct Status {
    pub(super) message: String,
    pub(super) automatic_root: Option<PathBuf>,
    pub(super) full_path: Option<PathBuf>,
    pub(super) generations: Vec<(String, String)>,
}

/// Include the last recorded location even if its volume is disconnected.
pub(super) fn status(db: &Path) -> Result<Status, StorageError> {
    let prefs = config::app()?.backup;
    let log = history(db)?;
    let store = SqliteStore::open_existing(db)?;
    let current = store.backup_preflight()?;
    let status = log.status(&current, Some(&prefs))?;
    let automatic = if !prefs.enabled {
        text("disabled").to_owned()
    } else if !configured(&prefs) {
        text("unconfigured").to_owned()
    } else {
        date(status.last_auto)
    };
    let offline = if status.last_full.is_some()
        && !status.available
        && status
            .last_check
            .is_none_or(|v| v.result == Integrity::Verified)
    {
        text("offline")
    } else {
        ""
    };
    let mut message = format!(
        "{} {}   {} {}{}\n{}     {} {}{}   {} {}{}",
        text("last-auto"),
        automatic,
        text("last-full"),
        date(status.last_full),
        offline,
        coverage_text(&status),
        text("external"),
        current.external,
        text("unit"),
        text("missing"),
        current.missing,
        text("unit")
    );
    if let Some(check) = status.last_check {
        message.push_str(&format!(
            "\n{} {}   {}",
            word("verify-date"),
            date(Some(check.checked)),
            check.message()
        ));
    }
    if status.checkpoints > 0 {
        message.push_str(&format!(
            "\n{}  {}{}  DB {}",
            word("checkpoints"),
            status.checkpoints,
            text("unit"),
            size(status.checkpoint_bytes)
        ));
    }
    let pending = store.pending_attachment_cleanup()?;
    if pending > 0 {
        message.push('\n');
        message.push_str(&crate::i18n::cleanup_warning(pending));
    }
    Ok(Status {
        message,
        automatic_root: log.automatic_root(&prefs),
        full_path: status.full_path,
        generations: log
            .forecast(&prefs, now())?
            .into_iter()
            .filter_map(|row| {
                let path = row.path.to_str()?.to_owned();
                let bytes = if row.database_bytes > 0 {
                    size(row.database_bytes)
                } else {
                    word("unknown").to_owned()
                };
                let action = word(if row.rotates {
                    "generation-prune"
                } else {
                    "generation-keep"
                });
                Some((
                    path,
                    format!("{}   DB {bytes}   {action}", date(Some(row.created))),
                ))
            })
            .collect(),
    })
}

fn idle(db: &Path, prefs: &BackupConfig, reminder: bool) -> Result<Option<String>, StorageError> {
    if !configured(prefs) && !reminder {
        return Ok(None);
    }
    let log = history(db)?;
    if configured(prefs) {
        let store = SqliteStore::open_existing(db)?;
        log.automatic(&store, prefs, Trigger::Idle, now())?;
    }
    if reminder {
        let current = SqliteStore::backup_reminder(db)?;
        let status = log.status(&current, Some(prefs))?;
        if current.works > 0 && status.remind(prefs, now()) {
            return Ok(Some(format!(
                "{}  {}",
                text("full-reminder"),
                coverage_text(&status)
            )));
        }
    }
    Ok(None)
}

// The timer also runs while the user is active. Avoid copying style
// favorites and other application settings into each background task.
fn idle_request(
    app: &crate::config::AppConfig,
    elapsed: Duration,
    reminded: bool,
) -> Option<(BackupConfig, bool)> {
    let prefs = &app.backup;
    let reminder = app.notifications && prefs.reminder && !reminded;
    (elapsed >= Duration::from_secs(prefs.idle_minutes * 60) && (configured(prefs) || reminder))
        .then(|| (prefs.clone(), reminder))
}

// One library per process. Its read-only windows never own an operation.
// Hold a guard for the entire import, including cancellation, or while a
// restore source is selected. The on-disk receipt lock remains authoritative.
static IMPORTS: AtomicUsize = AtomicUsize::new(0);
static RESTORES: AtomicUsize = AtomicUsize::new(0);

#[must_use]
pub(super) struct Operation(&'static AtomicUsize);

impl Operation {
    fn begin(counter: &'static AtomicUsize) -> Self {
        counter.fetch_add(1, Ordering::AcqRel);
        Self(counter)
    }

    pub(super) fn restore() -> Self {
        Self::begin(&RESTORES)
    }
}

impl Drop for Operation {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Blocker {
    Writing,
    Import,
    Restore,
}

fn blocked(view: &LibraryView) -> Option<Blocker> {
    if RESTORES.load(Ordering::Acquire) != 0 {
        Some(Blocker::Restore)
    } else if IMPORTS.load(Ordering::Acquire) != 0 {
        Some(Blocker::Import)
    } else if view.unavailable
        || view.editor.saving
        || view.classification.busy()
        || view.copying > 0
        || view.writing.busy()
        || view.verifying_index
    {
        Some(Blocker::Writing)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IdleStatus {
    Waiting,
    Deferred(Blocker),
    Retry(Instant),
    Running,
}

impl gpui::Global for IdleStatus {}

impl IdleStatus {
    fn display(self, cx: &mut gpui::App) {
        if cx.try_global::<Self>() != Some(&self) {
            cx.set_global(self);
        }
    }

    pub(super) fn message(self) -> Option<String> {
        let key = match self {
            Self::Waiting => return None,
            Self::Deferred(Blocker::Writing) => "idle-writing",
            Self::Deferred(Blocker::Import) => "idle-import",
            Self::Deferred(Blocker::Restore) => "idle-restore",
            Self::Running => "idle-running",
            Self::Retry(deadline) => {
                let delay = deadline.saturating_duration_since(Instant::now());
                let at = OffsetDateTime::now_utc() + delay;
                return Some(format!(
                    "{}  {} {:02}:{:02}:{:02} UTC",
                    word("idle-retry"),
                    at.date(),
                    at.hour(),
                    at.minute(),
                    at.second()
                ));
            }
        };
        Some(word(key).to_owned())
    }
}

#[derive(Default)]
struct Schedule {
    checked: Option<(i64, Instant)>,
    retry: Option<Instant>,
    failures: u32,
}

impl Schedule {
    fn check(
        &self,
        day: i64,
        input: Instant,
        now: Instant,
        blocker: Option<Blocker>,
    ) -> IdleStatus {
        if self.checked == Some((day, input)) {
            IdleStatus::Waiting
        } else if let Some(deadline) = self.retry.filter(|at| now < *at) {
            IdleStatus::Retry(deadline)
        } else if let Some(reason) = blocker {
            IdleStatus::Deferred(reason)
        } else {
            IdleStatus::Running
        }
    }

    // A failed attempt must not consume the idle slot. Notify only on the
    // first failure; keep the next attempt visible in the backup window.
    fn failed(&mut self, now: Instant) -> bool {
        let seconds = (60u64 << self.failures.min(5)).min(1800);
        self.retry = Some(now + Duration::from_secs(seconds));
        self.failures = self.failures.saturating_add(1);
        self.failures == 1
    }

    fn done(&mut self, day: i64, input: Instant) {
        *self = Self {
            checked: Some((day, input)),
            ..Self::default()
        };
    }
}

pub(super) fn start(db: PathBuf, window: &Window, cx: &mut Context<LibraryView>) {
    activity();
    IdleStatus::Waiting.display(cx);
    cx.observe_keystrokes(|_, _, _, _| activity()).detach();
    cx.spawn_in(window, async move |view, cx| {
        let mut schedule = Schedule::default();
        let mut reminded = None;
        loop {
            cx.background_executor()
                .timer(Duration::from_secs(30))
                .await;
            let Some(input) = LAST_INPUT.lock().ok().map(|last| *last) else {
                return;
            };
            let day = now().div_euclid(86400);
            let Ok(request) = view.update(cx, |this, cx| {
                let app = &this.prefs.app;
                let due = idle_request(app, input.elapsed(), reminded == Some(day));
                let status = if due.is_some() {
                    schedule.check(day, input, Instant::now(), blocked(this))
                } else if let Some(retry) = schedule.retry
                    && (configured(&app.backup) || (app.notifications && app.backup.reminder))
                {
                    // User activity can postpone the retry until the next idle period.
                    let idle_at = input + Duration::from_secs(app.backup.idle_minutes * 60);
                    IdleStatus::Retry(retry.max(idle_at))
                } else {
                    IdleStatus::Waiting
                };
                status.display(cx);
                due.filter(|_| status == IdleStatus::Running)
            }) else {
                return;
            };
            let Some((prefs, reminder)) = request else {
                continue;
            };
            if ACTIVE.swap(true, Ordering::AcqRel) {
                continue;
            }
            let database = db.clone();
            let result = cx
                .background_executor()
                .spawn(async move { idle(&database, &prefs, reminder) })
                .await;
            ACTIVE.store(false, Ordering::Release);
            let notice = match result {
                Ok(message) => {
                    schedule.done(day, input);
                    message.map(|msg| {
                        reminded = Some(day);
                        crate::ui::feedback::Toast::warning(msg)
                    })
                }
                Err(err) => schedule.failed(Instant::now()).then(|| {
                    crate::ui::feedback::Toast::error(
                        if matches!(err, StorageError::NestedSnapshot) {
                            word("nested")
                        } else {
                            text("auto-failed")
                        },
                    )
                }),
            };
            let status = schedule
                .retry
                .map_or(IdleStatus::Waiting, IdleStatus::Retry);
            if view
                .update_in(cx, |_, window, cx| {
                    status.display(cx);
                    if let Some(notice) = notice {
                        window.push_notification(notice, cx);
                    }
                })
                .is_err()
            {
                return;
            }
        }
    })
    .detach();
}
