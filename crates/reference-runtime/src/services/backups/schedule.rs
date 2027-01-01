//! Idle backup policy. The caller provides activity and clock samples.
#[cfg(test)]
mod tests;

use super::{Failure, configured, history::Coverage};
use crate::config::{AppConfig, BackupConfig};
use std::{
    path::Path,
    time::{Duration, Instant},
};

// The timer also runs while the user is active. Avoid copying style
// favorites and other application settings into each background task.
fn idle_request(
    app: &AppConfig,
    elapsed: Duration,
    reminded: bool,
) -> Option<(BackupConfig, bool)> {
    let prefs = &app.backup;
    let reminder = app.notifications && prefs.reminder && !reminded;
    (elapsed >= Duration::from_secs(prefs.idle_minutes * 60) && (configured(prefs) || reminder))
        .then(|| (prefs.clone(), reminder))
}

/// A competing operation that prevents an idle backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocker {
    Writing,
    Import,
    Restore,
}

impl Blocker {
    /// Combine in-process import and restore guards with the caller's write state.
    pub fn current(writing: bool) -> Option<Self> {
        if super::restoring() {
            Some(Self::Restore)
        } else if super::importing() {
            Some(Self::Import)
        } else {
            writing.then_some(Self::Writing)
        }
    }
}

/// State to display or monitor until the caller polls again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleStatus {
    Waiting,
    Deferred(Blocker),
    Retry(Instant),
    Running,
}

/// One request bound to the activity and UTC day that triggered it.
pub struct Request {
    day: i64,
    input: Instant,
    prefs: BackupConfig,
    reminder: bool,
}

/// Pass this result to the schedule that issued the request.
pub struct Completion {
    day: i64,
    input: Instant,
    result: Result<Option<Coverage>, Failure>,
}

impl Request {
    /// Perform the requested disk work outside the polling loop.
    pub fn run(self, db: &Path) -> Completion {
        Completion {
            day: self.day,
            input: self.input,
            result: super::idle(db, &self.prefs, self.reminder),
        }
    }
}

/// Track one library's idle periods, backoff and daily reminder.
#[derive(Default)]
pub struct Schedule {
    reminded: Option<i64>,
    checked: Option<(i64, Instant)>,
    retry: Option<Instant>,
    failures: u32,
}

impl Schedule {
    /// Poll with an explicit monotonic clock and current Unix timestamp.
    /// Run at most one request at a time, then call finish before polling again.
    pub fn poll(
        &self,
        app: &AppConfig,
        input: Instant,
        at: Instant,
        timestamp: i64,
        blocker: Option<Blocker>,
    ) -> (IdleStatus, Option<Request>) {
        let day = timestamp.div_euclid(86400);
        let due = idle_request(
            app,
            at.saturating_duration_since(input),
            self.reminded == Some(day),
        );
        let status = if due.is_some() {
            self.check(day, input, at, blocker)
        } else if let Some(retry) = self.retry
            && (configured(&app.backup) || (app.notifications && app.backup.reminder))
        {
            let idle_at = input + Duration::from_secs(app.backup.idle_minutes * 60);
            IdleStatus::Retry(retry.max(idle_at))
        } else {
            IdleStatus::Waiting
        };
        let request = due
            .filter(|_| status == IdleStatus::Running)
            .map(|(prefs, reminder)| Request {
                day,
                input,
                prefs,
                reminder,
            });
        (status, request)
    }

    /// Return the next state and an optional reminder or first failure notice.
    pub fn finish(
        &mut self,
        completion: Completion,
        at: Instant,
    ) -> (IdleStatus, Option<Result<Coverage, Failure>>) {
        let Completion { day, input, result } = completion;
        let notice = match result {
            Ok(message) => {
                self.done(day, input);
                message.map(|coverage| {
                    self.reminded = Some(day);
                    Ok(coverage)
                })
            }
            Err(error) => self.failed(at).then_some(Err(error)),
        };
        (
            self.retry.map_or(IdleStatus::Waiting, IdleStatus::Retry),
            notice,
        )
    }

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
            reminded: self.reminded,
            ..Self::default()
        };
    }
}
