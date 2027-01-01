//! Backup, recovery, retention and import protection without window state.
pub(crate) mod history;
mod rotation;
use self::history::{Coverage, Generation, History, Integrity, Trigger, Verification};
use crate::config::{self, BackupConfig};
use reference_storage::StorageError;
use reference_storage::{BackupReport, BackupReview, BackupStats, RestoreOptions, SqliteStore};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};
use time::OffsetDateTime;

/// Distinguish a completed backup awaiting rotation from a failed attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Busy,
    PendingCleanup,
    Nested,
    Unavailable,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Failure {}

impl From<StorageError> for Failure {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::PendingBackupCleanup => Self::PendingCleanup,
            StorageError::NestedSnapshot => Self::Nested,
            e if e.is_busy() => Self::Busy,
            _ => Self::Unavailable,
        }
    }
}

pub(crate) fn now() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

pub(crate) fn configured(prefs: &BackupConfig) -> bool {
    prefs.enabled && !prefs.directory.as_os_str().is_empty()
}

pub(crate) fn history(db: &Path) -> Result<History, StorageError> {
    History::open(db, &config::config_dir().join("backup-history"))
}

fn protect(db: &Path, prefs: &BackupConfig) -> Result<(), StorageError> {
    if configured(prefs) {
        let log = history(db)?;
        let store = SqliteStore::open_existing(db)?;
        // A complete checkpoint protects the mutation even when pruning
        // needs another attempt. The idle monitor reports pending cleanup.
        match log.automatic(&store, prefs, Trigger::Change, now()) {
            Ok(_) | Err(StorageError::PendingBackupCleanup) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

pub(crate) fn before_import(db: &Path, count: usize) -> Result<Operation, StorageError> {
    let guard = Operation::begin(&IMPORTS);
    let prefs = config::app()?.backup;
    if prefs.before_bulk_import && count >= prefs.bulk_import_threshold {
        protect(db, &prefs)?;
    }
    Ok(guard)
}

pub(crate) fn before_change(db: &Path) -> Result<(), StorageError> {
    protect(db, &config::app()?.backup)
}

pub(crate) fn restore(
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

pub(crate) fn record_full(
    db: &Path,
    target: &Path,
    stats: &BackupStats,
) -> Result<(), StorageError> {
    history(db)?.record_full(target, stats)
}

// One library per process. Its read-only windows never own an operation.
// Hold a guard for the entire import, including cancellation, or while a
// restore source is selected. The on-disk receipt lock remains authoritative.
static IMPORTS: AtomicUsize = AtomicUsize::new(0);
static RESTORES: AtomicUsize = AtomicUsize::new(0);

#[must_use]
pub(crate) struct Operation(&'static AtomicUsize);

impl Operation {
    fn begin(counter: &'static AtomicUsize) -> Self {
        counter.fetch_add(1, Ordering::AcqRel);
        Self(counter)
    }

    pub(crate) fn restore() -> Self {
        Self::begin(&RESTORES)
    }
}

impl Drop for Operation {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(crate) fn restoring() -> bool {
    RESTORES.load(Ordering::Acquire) != 0
}
pub(crate) fn importing() -> bool {
    IMPORTS.load(Ordering::Acquire) != 0
}

pub(crate) struct Overview {
    pub(crate) prefs: BackupConfig,
    pub(crate) external: u64,
    pub(crate) missing: u64,
    pub(crate) coverage: Coverage,
    pub(crate) pending: usize,
    pub(crate) automatic_root: Option<PathBuf>,
    pub(crate) generations: Vec<Generation>,
}

pub(crate) fn overview(db: &Path) -> Result<Overview, StorageError> {
    let prefs = config::app()?.backup;
    let log = history(db)?;
    let store = SqliteStore::open_existing(db)?;
    let current = store.backup_preflight()?;
    Ok(Overview {
        coverage: log.status(&current, Some(&prefs))?,
        pending: store.pending_attachment_cleanup()?,
        automatic_root: log.automatic_root(&prefs),
        generations: log.forecast(&prefs, now())?,
        external: current.external,
        missing: current.missing,
        prefs,
    })
}

// A valid archive may predate a local edit. Explicit verification checks
// present bytes, whereas reminders use metadata only.
pub(crate) fn verify_current(
    log: &History,
    db: &Path,
) -> Result<Option<(Verification, Option<u64>)>, StorageError> {
    let Some(check) = log.verify_latest(now())? else {
        return Ok(None);
    };
    let warning = if check.result == Integrity::Verified {
        let current = SqliteStore::open_existing(db)?.full_backup_preflight()?;
        let coverage = log.status(&current, None)?;
        (!coverage.available || coverage.count != 0).then_some(coverage.count)
    } else {
        None
    };
    Ok(Some((check, warning)))
}

pub(crate) fn idle(
    db: &Path,
    prefs: &BackupConfig,
    reminder: bool,
) -> Result<Option<Coverage>, Failure> {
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
            return Ok(Some(status));
        }
    }
    Ok(None)
}
