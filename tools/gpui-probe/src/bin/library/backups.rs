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
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use gpui::{Context, Window};
use gpui_kit::component::{WindowExt as _, notification::Notification};
use reference_storage::{BackupReport, BackupStats, RestoreOptions, SqliteStore, StorageError};
use time::OffsetDateTime;

use self::history::{Coverage, History, Trigger};
use crate::{
    LibraryView,
    config::{self, BackupConfig},
    files::text,
};

static ACTIVE: AtomicBool = AtomicBool::new(false);
static LAST_INPUT: LazyLock<Mutex<Instant>> = LazyLock::new(|| Mutex::new(Instant::now()));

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

pub(super) fn before_import(db: &Path, count: usize) -> Result<(), StorageError> {
    let prefs = config::app()?.backup;
    if prefs.before_bulk_import && count >= prefs.bulk_import_threshold {
        protect(db, &prefs)?;
    }
    Ok(())
}

pub(super) fn before_change(db: &Path) -> Result<(), StorageError> {
    protect(db, &config::app()?.backup)
}

pub(super) fn restore(
    db: &Path,
    source: &Path,
    target: &Path,
    options: &RestoreOptions,
) -> Result<BackupReport, StorageError> {
    let prefs = config::app()?.backup;
    if !configured(&prefs) {
        return SqliteStore::restore_snapshot(source, target, options);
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
    SqliteStore::restore_snapshot(source, target, options)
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

pub(super) fn status(db: &Path) -> Result<String, StorageError> {
    let prefs = config::app()?.backup;
    let log = history(db)?;
    let current = SqliteStore::open_existing(db)?.backup_preflight()?;
    let status = log.status(&current)?;
    let automatic = if !prefs.enabled {
        text("disabled").to_owned()
    } else if !configured(&prefs) {
        text("unconfigured").to_owned()
    } else {
        date(status.last_auto)
    };
    let offline = if status.last_full.is_some() && !status.available {
        text("offline")
    } else {
        ""
    };
    Ok(format!(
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
    ))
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
        let status = log.status(&current)?;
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

pub(super) fn start(db: PathBuf, window: &Window, cx: &mut Context<LibraryView>) {
    activity();
    cx.observe_keystrokes(|_, _, _, _| activity()).detach();
    cx.spawn_in(window, async move |view, cx| {
        let mut checked = None;
        let mut reminded = None;
        loop {
            cx.background_executor()
                .timer(Duration::from_secs(30))
                .await;
            let Ok(prefs) = view.update(cx, |this, cx| {
                if this.unavailable
                    || this.editor.saving
                    || this.classification.busy()
                    || this.copying > 0
                    || cx.windows().len() > 1
                {
                    return None;
                }
                Some(this.prefs.app.clone())
            }) else {
                return;
            };
            let Some(prefs) = prefs else { continue };
            let Some(input) = LAST_INPUT.lock().ok().map(|last| *last) else {
                return;
            };
            let day = now().div_euclid(86400);
            if input.elapsed() < Duration::from_secs(prefs.backup.idle_minutes * 60)
                || checked == Some((day, input))
                || ACTIVE.swap(true, Ordering::AcqRel)
            {
                continue;
            }
            checked = Some((day, input));
            let reminder = prefs.notifications && prefs.backup.reminder && reminded != Some(day);
            let database = db.clone();
            let result = cx
                .background_executor()
                .spawn(async move { idle(&database, &prefs.backup, reminder) })
                .await;
            ACTIVE.store(false, Ordering::Release);
            let notice = match result {
                Ok(Some(msg)) => {
                    reminded = Some(day);
                    Notification::warning(msg)
                }
                Ok(None) => continue,
                Err(_) => Notification::error(text("auto-failed")),
            };
            if view
                .update_in(cx, |_, window, cx| window.push_notification(notice, cx))
                .is_err()
            {
                return;
            }
        }
    })
    .detach();
}
