//! Freeze the choices shown for confirmation. Recheck them before saving.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use reference_storage::{
    BackupStats, RestoreOptions, SqliteStore, StorageError, StorageError::Snapshot,
};

use crate::{
    backups,
    files::{Outcome, snapshot, text},
};

#[derive(Clone, Debug)]
pub(super) enum Mode {
    Backup {
        zip: bool,
    },
    Restore {
        source: PathBuf,
        options: RestoreOptions,
    },
}

#[derive(Clone, Debug)]
pub(super) struct Plan {
    pub(super) target: PathBuf,
    pub(super) mode: Mode,
}

#[derive(Clone)]
pub(super) struct Preview {
    pub(super) plan: Plan,
    pub(super) stats: BackupStats,
    pub(super) needed: u64,
    pub(super) free: u64,
}

impl Plan {
    pub(super) fn check(&self, db: &Path) -> Result<Preview, StorageError> {
        let target = &self.target;
        let parent = target.parent().ok_or(Snapshot)?;
        if !target.is_absolute() || target.file_name().is_none() || !db.is_file() {
            return Err(Snapshot);
        }
        match target.symlink_metadata() {
            Ok(m) if m.is_dir() && fs::read_dir(target)?.next().is_none() => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            _ => return Err(Snapshot),
        }
        let parent = parent.canonicalize()?;
        if parent.starts_with(db.canonicalize()?.with_added_extension("files")) {
            return Err(Snapshot);
        }
        let free = fs4::available_space(&parent)?;
        let stats = match &self.mode {
            Mode::Backup { zip } => {
                if *zip && target.with_added_extension("zip").try_exists()? {
                    return Err(Snapshot);
                }
                SqliteStore::open_existing(db)?.full_backup_preflight()?
            }
            Mode::Restore { source, options } => {
                for resource in std::iter::once(source).chain(options.rescue.iter()) {
                    if parent.starts_with(resource.canonicalize()?) {
                        return Err(Snapshot);
                    }
                }
                SqliteStore::restore_preflight(source, options)?
            }
        };
        let copies = if matches!(self.mode, Mode::Backup { zip: true }) {
            2
        } else {
            1
        };
        let needed = stats
            .database_bytes
            .saturating_add(stats.bytes)
            .saturating_mul(copies);
        Ok(Preview {
            plan: self.clone(),
            stats,
            needed,
            free,
        })
    }
}

impl Preview {
    pub(super) fn execute(
        &self,
        db: &Path,
        allow_partial: bool,
        progress: impl Fn(u64, u64),
    ) -> Result<Outcome, StorageError> {
        if (self.stats.missing > 0) != allow_partial || self.needed > self.free {
            return Err(Snapshot);
        }
        let target = &self.plan.target;
        // Do not carry partial consent over to a different missing set.
        if allow_partial {
            let mut checked = self.plan.check(db)?.stats;
            checked.created = self.stats.created;
            if checked != self.stats {
                return Err(Snapshot);
            }
        }
        match &self.plan.mode {
            Mode::Backup { zip } => {
                let report =
                    SqliteStore::open_existing(db)?.full_backup(target, allow_partial, progress)?;
                let saved = SqliteStore::verify_backup(target)?;
                let mut done = snapshot(
                    report,
                    if saved.partial {
                        "partial-saved"
                    } else {
                        "saved"
                    },
                );
                if !saved.partial && backups::record_full(db, target, &saved).is_err() {
                    done.message.push_str(text("history-failed"));
                }
                if *zip {
                    let file = target.with_added_extension("zip");
                    done.message.push_str(text(
                        if SqliteStore::export_backup_zip(target, &file).is_ok() {
                            "zip-saved"
                        } else {
                            "zip-failed"
                        },
                    ));
                }
                Ok(done)
            }
            Mode::Restore { source, options } => {
                let mut options = options.clone();
                options.allow_partial = allow_partial;
                let report = backups::restore(db, source, target, &options)?;
                let message = if report.missing > 0 {
                    "partial-restored"
                } else {
                    "restored"
                };
                Ok(snapshot(report, message))
            }
        }
    }
}
