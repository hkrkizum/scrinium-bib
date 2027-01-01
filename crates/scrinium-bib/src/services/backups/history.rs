//! Local receipts for this library's backups.

use std::{
    collections::HashSet,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use reference_storage::{BackupStats, SqliteStore, StorageError, StorageError::Snapshot};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::rotation;
use crate::config::BackupConfig;

const RECENT_CHANGES: usize = 3;

type Result<T> = std::result::Result<T, StorageError>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trigger {
    Idle,
    Change,
    Restore,
}

#[derive(Serialize, Deserialize)]
struct Receipt {
    path: PathBuf,
    created: i64,
    fingerprint: String,
    #[serde(default)]
    before_change: bool,
    #[serde(default)]
    database_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    check: Option<Verification>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) enum Integrity {
    Verified,
    Invalid,
    Unavailable,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Verification {
    pub(crate) checked: i64,
    pub(crate) result: Integrity,
}

impl Receipt {
    fn new(path: &Path, stats: &BackupStats) -> Self {
        Self {
            path: path.to_path_buf(),
            created: stats.created,
            fingerprint: stats.fingerprint.clone(),
            before_change: false,
            database_bytes: stats.database_bytes,
            check: None,
        }
    }

    fn matches(&self, library: &str, automatic: bool, stats: &BackupStats) -> bool {
        !stats.partial
            && stats.automatic == automatic
            && stats.library_id == library
            && stats.created == self.created
            && stats.fingerprint == self.fingerprint
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ledger {
    full: Option<Receipt>,
    automatic: Vec<Receipt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pending: Vec<Pending>,
}

#[derive(Serialize, Deserialize)]
struct Pending {
    receipt: Receipt,
    seal: Option<String>,
}

impl Pending {
    fn seal(receipt: &Receipt, library: &str) -> Result<String> {
        SqliteStore::prepare_automatic_cleanup(
            &receipt.path,
            library,
            receipt.created,
            &receipt.fingerprint,
        )
    }
}

pub(crate) struct History {
    id: String,
    file: PathBuf,
    _guard: File,
}

pub(crate) struct Generation {
    pub(crate) path: PathBuf,
    pub(crate) created: i64,
    pub(crate) database_bytes: u64,
    pub(crate) rotates: bool,
}

fn retention(config: &BackupConfig, entries: impl Iterator<Item = (i64, bool)>) -> Vec<bool> {
    let (times, changes): (Vec<_>, Vec<_>) = entries.unzip();
    let mut retained = rotation::keep(&times, [config.daily, config.weekly, config.monthly]);
    for (keep, _) in retained
        .iter_mut()
        .zip(changes)
        .filter(|(_, change)| *change)
        .take(RECENT_CHANGES)
    {
        *keep = true;
    }
    retained
}

impl History {
    pub(crate) fn open(db: &Path, directory: &Path) -> Result<Self> {
        let id = SqliteStore::retention_identity(db)?;
        fs::create_dir_all(directory)?;
        let guard = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join(format!("{id}.lock")))?;
        guard.lock()?;
        Ok(Self {
            file: directory.join(format!("{id}.json")),
            id,
            _guard: guard,
        })
    }

    fn read(&self) -> Result<Ledger> {
        match File::open(&self.file) {
            Ok(file) => serde_json::from_reader(io::BufReader::new(file)).map_err(|_| Snapshot),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Ledger::default()),
            Err(err) => Err(err.into()),
        }
    }

    fn save(&self, history: &Ledger) -> Result<()> {
        let mut tmp = tempfile::NamedTempFile::new_in(self.file.parent().ok_or(Snapshot)?)?;
        serde_json::to_writer(&mut tmp, history).map_err(|_| Snapshot)?;
        tmp.as_file().sync_all()?;
        tmp.persist(&self.file).map_err(|e| e.error)?;
        Ok(())
    }

    pub(crate) fn record_full(&self, target: &Path, stats: &BackupStats) -> Result<()> {
        if stats.automatic || stats.partial || stats.missing != 0 || stats.library_id != self.id {
            return Err(Snapshot);
        }
        let mut history = self.read()?;
        history.full = Some(Receipt::new(target, stats));
        self.save(&history)
    }

    pub(crate) fn verify_latest(&self, checked: i64) -> Result<Option<Verification>> {
        let mut history = self.read()?;
        let Some(receipt) = history.full.as_mut() else {
            return Ok(None);
        };
        let result = if !receipt.path.is_dir() {
            Integrity::Unavailable
        } else if SqliteStore::verify_backup(&receipt.path)
            .is_ok_and(|s| receipt.matches(&self.id, false, &s))
        {
            Integrity::Verified
        } else {
            Integrity::Invalid
        };
        let verification = Verification { checked, result };
        receipt.check = Some(verification);
        self.save(&history)?;
        Ok(Some(verification))
    }

    pub(crate) fn status(
        &self,
        current: &BackupStats,
        config: Option<&BackupConfig>,
    ) -> Result<Coverage> {
        let history = self.read()?;
        let full = history.full.as_ref().and_then(|r| {
            // Reading a valid manifest cannot undo a failed file check.
            if r.check.is_some_and(|v| v.result != Integrity::Verified) {
                return None;
            }
            // A disconnected backup drive is not proof of PDF coverage.
            SqliteStore::backup_info(&r.path)
                .ok()
                .filter(|stats| r.matches(&self.id, false, stats))
        });
        let mut coverage = Coverage::between(current, full.as_ref());
        coverage.last_check = history.full.as_ref().and_then(|r| r.check);
        coverage.last_full = history.full.as_ref().map(|r| r.created);
        coverage.full_path = history.full.map(|r| r.path);
        let root = config.and_then(|c| self.automatic_root(c));
        let active = history
            .automatic
            .iter()
            .filter(|r| root.as_ref().is_some_and(|dir| owns(dir, &r.path)));
        coverage.last_auto = active.clone().next().map(|r| r.created);
        for copy in active.filter(|r| r.before_change).take(RECENT_CHANGES) {
            coverage.checkpoints += 1;
            coverage.checkpoint_bytes = coverage
                .checkpoint_bytes
                .saturating_add(copy.database_bytes);
        }
        Ok(coverage)
    }

    /// The configured per-library directory, even before its first snapshot.
    pub(crate) fn automatic_root(&self, config: &BackupConfig) -> Option<PathBuf> {
        (!config.directory.as_os_str().is_empty())
            .then(|| config.directory.join(format!("Scrinium-{}", self.id)))
    }

    /// Estimate the next distinct pre-change snapshot from receipts only.
    /// Never use this estimate to authorize a deletion or a restore.
    pub(crate) fn forecast(&self, config: &BackupConfig, now: i64) -> Result<Vec<Generation>> {
        let Some(root) = self.automatic_root(config) else {
            return Ok(Vec::new());
        };
        let mut records = self.read()?.automatic;
        records.retain(|r| owns(&root, &r.path));
        records.sort_by_key(|r| std::cmp::Reverse(r.created));
        let active = config.enabled && records.first().is_none_or(|r| r.created <= now);
        let keep = retention(
            config,
            std::iter::once((now, true))
                .chain(records.iter().map(|r| (r.created, r.before_change))),
        );
        Ok(records
            .into_iter()
            .zip(keep.into_iter().skip(1))
            .map(|(r, keep)| Generation {
                path: r.path,
                created: r.created,
                database_bytes: r.database_bytes,
                rotates: active && !keep,
            })
            .collect())
    }

    pub(crate) fn automatic(
        &self,
        store: &SqliteStore,
        config: &BackupConfig,
        trigger: Trigger,
        now: i64,
    ) -> Result<Option<PathBuf>> {
        self.automatic_verified(store, config, trigger, now, SqliteStore::verify_backup)
    }

    fn automatic_verified(
        &self,
        store: &SqliteStore,
        config: &BackupConfig,
        trigger: Trigger,
        now: i64,
        mut verify: impl FnMut(&Path) -> Result<BackupStats>,
    ) -> Result<Option<PathBuf>> {
        SqliteStore::check_backup_parent(&config.directory)?;
        let root = self.automatic_root(config).ok_or(Snapshot)?;
        match fs::create_dir(&root) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
        SqliteStore::check_backup_parent(&root)?;
        let mut history = self.read()?;
        // Never discover deletion candidates by scanning the destination. A
        // manual copy, even with an automatic-looking name, has no receipt.
        // Preserve the receipts for other roots and unavailable copies. They
        // are never candidates for promotion or pruning until verified again.
        let mut candidates = Vec::new();
        let mut inactive = Vec::new();
        for receipt in std::mem::take(&mut history.automatic) {
            if !owns(&root, &receipt.path)
                || !verify(&receipt.path).is_ok_and(|s| receipt.matches(&self.id, true, &s))
            {
                inactive.push(receipt);
                continue;
            }
            // A valid latest snapshot already covers this idle interval.
            // Never bypass verification for cleanup, restoration or promotion.
            if trigger == Trigger::Idle
                && history.pending.is_empty()
                && candidates.is_empty()
                && receipt.created.div_euclid(86400) == now.div_euclid(86400)
            {
                return Ok(None);
            }
            candidates.push(receipt);
        }
        // The ledger is newest operation first. A future-dated receipt
        // must not overshadow the snapshot made after a clock adjustment.
        let retry = trigger != Trigger::Restore
            && !candidates.is_empty()
            && candidates.iter().all(|r| r.created <= now);
        let latest = candidates.first();
        if trigger == Trigger::Idle
            && latest.is_some_and(|r| r.created.div_euclid(86400) == now.div_euclid(86400))
        {
            if retry {
                history.automatic = candidates;
                history.automatic.extend(inactive);
                self.retry_cleanup(&root, &mut history)?;
            }
            return Ok(None);
        }
        let current = store.backup_preflight()?;
        if current.library_id != self.id {
            return Err(Snapshot);
        }
        if latest.is_some_and(|r| r.fingerprint == current.fingerprint) {
            // An idle generation can already contain the exact pre-operation
            // bytes. Promote the receipt instead of duplicating a large DB.
            if trigger != Trigger::Idle
                && let Some(first) = candidates.first_mut()
                && !first.before_change
            {
                first.before_change = true;
                first.database_bytes = current.database_bytes;
                history.automatic = candidates;
                history.automatic.extend(inactive);
                self.save(&history)?;
            } else {
                history.automatic = candidates;
                history.automatic.extend(inactive);
            }
            if retry {
                self.retry_cleanup(&root, &mut history)?;
            }
            return Ok(None);
        }
        if fs4::available_space(&root)? < current.database_bytes {
            return Err(Snapshot);
        }
        let target = root.join(format!(
            "auto-{}",
            OffsetDateTime::now_utc().unix_timestamp_nanos()
        ));
        if target.try_exists()? {
            return Err(Snapshot);
        }
        store.automatic_backup(&target)?;
        let result = SqliteStore::verify_backup(&target)?;
        if result.library_id != self.id || !result.automatic || result.partial {
            return Err(Snapshot);
        }
        let mut first = Receipt::new(&target, &result);
        first.before_change = trigger != Trigger::Idle;
        // A clock adjustment must not turn the previous newest into a stale
        // copy. Suspend pruning until wall time catches up.
        let backward = candidates
            .iter()
            .any(|r| r.created > first.created || r.created > now);
        if !backward {
            candidates.sort_by_key(|r| std::cmp::Reverse(r.created));
        }
        candidates.insert(0, first);
        let retain = retention(
            config,
            candidates.iter().map(|r| (r.created, r.before_change)),
        );
        // The next restore may be using an older generation as its source.
        let (kept, stale): (Vec<_>, Vec<_>) = candidates
            .into_iter()
            .enumerate()
            .partition(|(i, _)| backward || trigger == Trigger::Restore || retain[*i]);
        history.automatic = kept.into_iter().map(|(_, r)| r).chain(inactive).collect();
        // Persist the generation and every cleanup authorization together.
        // A failure to recheck a candidate must not orphan the new backup.
        history
            .pending
            .extend(stale.into_iter().map(|(_, receipt)| Pending {
                receipt,
                seal: None,
            }));
        self.save(&history)?;
        if !backward && trigger != Trigger::Restore {
            self.retry_cleanup(&root, &mut history)?;
        }
        Ok(Some(target))
    }

    fn retry_cleanup(&self, root: &Path, history: &mut Ledger) -> Result<()> {
        let before = history.pending.len();
        // A pending entry without a seal cannot authorize file removal.
        // Commit the seal before the first unlink so a partially removed
        // directory can still be authenticated after a crash.
        let mut changed = false;
        for job in &mut history.pending {
            if job.seal.is_none()
                && owns(root, &job.receipt.path)
                && let Ok(seal) = Pending::seal(&job.receipt, &self.id)
            {
                job.seal = Some(seal);
                changed = true;
            }
        }
        if changed {
            self.save(history)
                .map_err(|_| StorageError::PendingBackupCleanup)?;
        }
        let mut failed = false;
        history.pending.retain(|job| {
            let path = &job.receipt.path;
            if !owns(root, path) {
                return true;
            }
            if history.automatic.iter().any(|r| r.path == *path)
                || job.seal.as_ref().is_none_or(|seal| {
                    SqliteStore::resume_automatic_cleanup(root, path, &self.id, seal).is_err()
                })
            {
                failed = true;
                return true;
            }
            false
        });
        if before != history.pending.len() {
            self.save(history)
                .map_err(|_| StorageError::PendingBackupCleanup)?;
        }
        if failed {
            return Err(StorageError::PendingBackupCleanup);
        }
        Ok(())
    }
}

fn owns(root: &Path, path: &Path) -> bool {
    path.parent() == Some(root)
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix("auto-"))
            .is_some_and(|stamp| !stamp.is_empty() && stamp.bytes().all(|c| c.is_ascii_digit()))
}

pub(crate) struct Coverage {
    pub(crate) checkpoints: usize,
    pub(crate) checkpoint_bytes: u64,
    pub(crate) count: u64,
    pub(crate) bytes: u64,
    pub(crate) last_full: Option<i64>,
    pub(crate) full_path: Option<PathBuf>,
    pub(crate) last_auto: Option<i64>,
    pub(crate) last_check: Option<Verification>,
    pub(crate) available: bool,
}

impl Coverage {
    pub(crate) fn between(current: &BackupStats, full: Option<&BackupStats>) -> Self {
        let full = full.filter(|s| !s.partial && !s.automatic);
        let hashes = full
            .into_iter()
            .flat_map(|s| &s.pdf_hashes)
            .collect::<HashSet<_>>();
        let mut count = current.managed.saturating_add(current.external);
        let mut bytes = 0u64;
        for (hash, &size) in current.pdf_hashes.iter().zip(&current.pdf_sizes) {
            if !hash.is_empty() && hashes.contains(hash) {
                count = count.saturating_sub(1);
            } else {
                bytes = bytes.saturating_add(size);
            }
        }
        Self {
            checkpoints: 0,
            checkpoint_bytes: 0,
            count,
            bytes,
            last_full: full.map(|s| s.created),
            full_path: None,
            last_auto: None,
            last_check: None,
            available: full.is_some(),
        }
    }

    pub(crate) fn remind(&self, prefs: &BackupConfig, now: i64) -> bool {
        !self.available
            || self.count >= prefs.unprotected_pdf_count
            || self.bytes >= prefs.unprotected_size_mb.saturating_mul(1_048_576)
            || self.last_full.is_none_or(|t| {
                now.saturating_sub(t) >= prefs.days_since_full_backup.saturating_mul(86400) as i64
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_same_day_checks_latest_generation_once()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let store = SqliteStore::open(&db)?;
        let config = BackupConfig {
            directory: dir.path().to_owned(),
            ..Default::default()
        };
        let log = History::open(&db, &dir.path().join("history"))?;
        let root = log.automatic_root(&config).ok_or("root")?;
        fs::create_dir_all(&root)?;
        let mut history = log.read()?;
        for n in 1..=3 {
            let generation = root.join(format!("auto-{n}"));
            store.automatic_backup(&generation)?;
            let stats = SqliteStore::verify_backup(&generation)?;
            history
                .automatic
                .insert(0, Receipt::new(&generation, &stats));
        }
        log.save(&history)?;
        let latest = &history.automatic[0];
        let mut checked = Vec::new();
        let mut bytes = 0u64;
        let result =
            log.automatic_verified(&store, &config, Trigger::Idle, latest.created, |path| {
                checked.push(path.to_owned());
                let stats = SqliteStore::verify_backup(path)?;
                bytes += stats.database_bytes;
                Ok(stats)
            })?;
        assert!(result.is_none());
        assert_eq!(checked.as_slice(), std::slice::from_ref(&latest.path));
        assert_eq!(bytes, latest.database_bytes);
        assert!(bytes > 0);
        println!(
            "\nPERF_S02 {{\"bytes_copied\":{bytes},\"generations_verified\":{}}}",
            checked.len()
        );
        assert_eq!(log.read()?.automatic.len(), 3);
        Ok(())
    }

    #[test]
    fn restart_after_saved_ledger_retries_only_safe_generations()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let store = SqliteStore::open(&db)?;
        let config = BackupConfig {
            directory: dir.path().to_owned(),
            ..Default::default()
        };
        let history = dir.path().join("history");
        let log = History::open(&db, &history)?;
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let kept = log
            .automatic(&store, &config, Trigger::Idle, now)?
            .ok_or("kept")?;
        let stale = kept.with_file_name("auto-123");
        store.automatic_backup(&stale)?;
        let stats = SqliteStore::verify_backup(&stale)?;
        let mut data = log.read()?;
        let receipt = Receipt::new(&stale, &stats);
        let seal = Some(Pending::seal(&receipt, &log.id)?);
        data.pending.push(Pending { receipt, seal });
        log.save(&data)?;
        drop(log);
        // A crash after writing the queue and deleting a single file. A
        // foreign file prevents deletion until the owner removes it.
        fs::remove_file(stale.join("README.html"))?;
        let extra = stale.join("personal");
        fs::write(&extra, "notes")?;
        let log = History::open(&db, &history)?;
        let time = stats.created;
        assert!(matches!(
            log.automatic(&store, &config, Trigger::Idle, time),
            Err(StorageError::PendingBackupCleanup)
        ));
        assert_eq!(log.read()?.pending.len(), 1);
        assert_eq!(fs::read_to_string(&extra)?, "notes");
        fs::remove_file(extra)?;
        log.automatic(&store, &config, Trigger::Restore, time)?;
        log.automatic(&store, &config, Trigger::Idle, time - 86400)?;
        assert!(stale.exists());
        assert_eq!(log.automatic(&store, &config, Trigger::Idle, time)?, None);
        assert!(!stale.exists());
        assert!(log.read()?.pending.is_empty());
        assert!(SqliteStore::verify_backup(&kept)?.automatic);
        Ok(())
    }
}
