//! The library window owns one idle monitor. Snapshot and status I/O run
//! off the UI thread; the same on-disk receipt lock serializes event backups.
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

pub(super) use crate::services::backups::Operation;
#[cfg(test)]
use crate::services::backups::history::{self, Trigger};
use crate::services::backups::{
    self, Failure, configured,
    history::{Coverage, History, Integrity, Verification},
    now,
};
#[cfg(test)]
use crate::services::operations::fixtures::SqliteStore;
use gpui::{Context, Window};
use gpui_kit::component::WindowExt as _;
use time::OffsetDateTime;

#[cfg(test)]
use crate::config::BackupConfig;
use crate::services::backups::schedule::{Blocker, IdleStatus as State, Schedule};
use crate::{i18n::file_text as text, ui::LibraryView};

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

trait VerificationText {
    fn message(self) -> &'static str;
}

impl VerificationText for Verification {
    fn message(self) -> &'static str {
        word(match self.result {
            Integrity::Verified => "verify-valid",
            Integrity::Invalid => "verify-invalid",
            Integrity::Unavailable => "verify-unavailable",
        })
    }
}

pub(super) fn verify(db: &Path) -> Result<(String, bool), Failure> {
    verify_current(&backups::history(db)?, db)
}

fn verify_current(log: &History, db: &Path) -> Result<(String, bool), Failure> {
    match backups::verify_current(log, db)? {
        None => Ok((word("verify-none").into(), false)),
        Some((v, Some(count))) => Ok((
            format!(
                "{}  {} {}{}",
                v.message(),
                word("verify-live-warning"),
                count,
                text("unit")
            ),
            false,
        )),
        Some((v, None)) if v.result == Integrity::Verified => {
            Ok((format!("{}  {}", v.message(), word("verify-next")), true))
        }
        Some((v, None)) => Ok((v.message().into(), false)),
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
pub(super) fn status(db: &Path) -> Result<Status, Failure> {
    let backups::Overview {
        prefs,
        external,
        missing,
        coverage: status,
        pending,
        automatic_root,
        generations,
    } = backups::overview(db)?;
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
        external,
        text("unit"),
        text("missing"),
        missing,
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
    if pending > 0 {
        message.push('\n');
        message.push_str(&crate::i18n::cleanup_warning(pending));
    }
    Ok(Status {
        message,
        automatic_root,
        full_path: status.full_path,
        generations: generations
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct IdleStatus(State);

impl gpui::Global for IdleStatus {}

impl IdleStatus {
    pub(super) const WAITING: Self = Self(State::Waiting);

    fn display(self, cx: &mut gpui::App) {
        if cx.try_global::<Self>() != Some(&self) {
            cx.set_global(self);
        }
    }

    pub(super) fn message(self) -> Option<String> {
        let key = match self.0 {
            State::Waiting => return None,
            State::Deferred(Blocker::Writing) => "idle-writing",
            State::Deferred(Blocker::Import) => "idle-import",
            State::Deferred(Blocker::Restore) => "idle-restore",
            State::Running => "idle-running",
            State::Retry(deadline) => {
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

pub(super) fn start(db: PathBuf, window: &Window, cx: &mut Context<LibraryView>) {
    activity();
    IdleStatus::WAITING.display(cx);
    cx.observe_keystrokes(|_, _, _, _| activity()).detach();
    cx.spawn_in(window, async move |view, cx| {
        let mut schedule = Schedule::default();
        loop {
            cx.background_executor()
                .timer(Duration::from_secs(30))
                .await;
            let Some(input) = LAST_INPUT.lock().ok().map(|last| *last) else {
                return;
            };
            let Ok(request) = view.update(cx, |this, cx| {
                let writing = this.unavailable
                    || this.editor.saving
                    || this.classification.busy()
                    || this.copying > 0
                    || this.writing.busy()
                    || this.verifying_index;
                let (status, request) = schedule.poll(
                    &this.prefs.app,
                    input,
                    Instant::now(),
                    now(),
                    Blocker::current(writing),
                );
                IdleStatus(status).display(cx);
                request
            }) else {
                return;
            };
            let Some(request) = request else {
                continue;
            };
            if ACTIVE.swap(true, Ordering::AcqRel) {
                continue;
            }
            let database = db.clone();
            let result = cx
                .background_executor()
                .spawn(async move { request.run(&database) })
                .await;
            ACTIVE.store(false, Ordering::Release);
            let (status, notice) = schedule.finish(result, Instant::now());
            let notice = notice.map(|outcome| match outcome {
                Ok(msg) => crate::ui::feedback::Toast::warning(format!(
                    "{}  {}",
                    text("full-reminder"),
                    coverage_text(&msg)
                )),
                Err(err) => crate::ui::feedback::Toast::error(match err {
                    Failure::PendingCleanup => word("cleanup-retry"),
                    Failure::Nested => word("nested"),
                    _ => text("auto-failed"),
                }),
            });
            if view
                .update_in(cx, |_, window, cx| {
                    IdleStatus(status).display(cx);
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
