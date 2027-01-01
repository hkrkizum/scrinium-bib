//! Freeze the choices shown for confirmation. Recheck them before saving.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use reference_storage::{
    BackupReview, MissingPdf, RestoreOptions, SqliteStore, StorageError, StorageError::Snapshot,
};

use super::{Outcome, snapshot, text};
use crate::services::backups;
fn word(key: &'static str) -> &'static str {
    crate::i18n::backups(key).unwrap_or(key)
}

/// Source selection cannot pre-authorize a partial restore. Only a reviewed
/// plan receives that decision, separately, when execution is requested.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RestoreInput {
    pub library: Option<PathBuf>,
    pub rescue: Option<PathBuf>,
    pub relink: bool,
}

impl RestoreInput {
    fn for_storage(&self, allow_partial: bool) -> RestoreOptions {
        RestoreOptions {
            library: self.library.clone(),
            rescue: self.rescue.clone(),
            relink: self.relink,
            allow_partial,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Backup {
        zip: bool,
    },
    Restore {
        source: PathBuf,
        options: RestoreInput,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub target: PathBuf,
    pub mode: Mode,
}

pub struct Preview {
    plan: Plan,
    review: BackupReview,
    pub changes: String,
    needed: u64,
    free: u64,
}

impl Plan {
    pub fn check(&self, db: &Path) -> Result<Preview, StorageError> {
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
        SqliteStore::check_backup_parent(parent)?;
        let parent = parent.canonicalize()?;
        if parent.starts_with(db.canonicalize()?.with_added_extension("files")) {
            return Err(Snapshot);
        }
        let free = fs4::available_space(&parent)?;
        let review = match &self.mode {
            Mode::Backup { zip } => {
                if *zip && target.with_added_extension("zip").try_exists()? {
                    return Err(Snapshot);
                }
                SqliteStore::open_existing(db)?.review_backup()?
            }
            Mode::Restore { source, options } => {
                for resource in std::iter::once(source).chain(options.rescue.iter()) {
                    if parent.starts_with(resource.canonicalize()?) {
                        return Err(Snapshot);
                    }
                }
                SqliteStore::review_restore(source, &options.for_storage(false))?
            }
        };
        let copies = if matches!(self.mode, Mode::Backup { zip: true }) {
            2
        } else {
            1
        };
        let stats = review.stats();
        let needed = stats
            .database_bytes
            .saturating_add(review.copy_bytes())
            .saturating_mul(copies);
        Ok(Preview {
            plan: self.clone(),
            review,
            changes: String::new(),
            needed,
            free,
        })
    }
}

pub fn describe(pdf: &MissingPdf) -> String {
    let hash = pdf.sha256.as_deref().unwrap_or_else(|| word("unknown"));
    let name: String = pdf
        .name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect();
    format!("#{}   #{}   {:.12}   {}", pdf.work_id, pdf.id, hash, name)
}

fn difference(items: &[MissingPdf], other: &[MissingPdf], key: &'static str) -> Option<String> {
    let mut changed = items.iter().filter(|item| {
        other
            .binary_search_by_key(&(item.work_id, item.id), |p| (p.work_id, p.id))
            .ok()
            .is_none_or(|index| &other[index] != *item)
    });
    let first = describe(changed.next()?);
    let remaining = changed.count();
    let mut message = format!("{}   {first}", word(key));
    if remaining > 0 {
        message.push_str(&format!(
            "  {} {remaining}{}",
            word("missing-rest"),
            text("unit")
        ));
    }
    Some(message)
}

/// A changed backup requires a new explicit decision, never an automatic retry.
pub enum Confirmation {
    /// The action succeeded.
    Done(Box<Outcome>),
    /// Review these new facts before proceeding.
    Changed(Box<Preview>),
}

impl Preview {
    /// The exact request accepted by preflight.
    pub fn plan(&self) -> &Plan {
        &self.plan
    }
    /// Read-only evidence for this decision.
    pub fn review(&self) -> &BackupReview {
        &self.review
    }
    /// Disk budget shown to the reviewer.
    pub fn space(&self) -> (u64, u64) {
        (self.needed, self.free)
    }
    /// Whether the destination can hold the proposed copies.
    pub fn fits(&self) -> bool {
        self.needed <= self.free
    }

    /// Confirm the entire displayed plan, including its exact set of missing PDFs.
    /// A failed write can request new consent but must never repeat the write.
    pub fn confirm(
        &self,
        db: &Path,
        progress: impl Fn(u64, u64),
    ) -> Result<Confirmation, StorageError> {
        match self.execute(db, self.review.stats().missing > 0, progress) {
            Ok(done) => Ok(Confirmation::Done(Box::new(done))),
            Err(error) => {
                if !error.is_busy()
                    && let Some(next) = self.recheck(db)
                {
                    return Ok(Confirmation::Changed(Box::new(next)));
                }
                Err(error)
            }
        }
    }

    /// Never retry a write. Show an updated preflight for a separate confirmation.
    pub fn recheck(&self, db: &Path) -> Option<Self> {
        let mut next = self.plan.check(db).ok()?;
        if self.review == next.review {
            return None;
        }
        let before = self.review.missing();
        let after = next.review.missing();
        next.changes = [
            difference(after, before, "missing-more"),
            difference(before, after, "missing-less"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n");
        if next.changes.is_empty() {
            next.changes = word("missing-change").into();
        }
        Some(next)
    }

    pub fn execute(
        &self,
        db: &Path,
        allow_partial: bool,
        progress: impl Fn(u64, u64),
    ) -> Result<Outcome, StorageError> {
        if (self.review.stats().missing > 0) != allow_partial || !self.fits() {
            return Err(Snapshot);
        }
        let target = &self.plan.target;
        match &self.plan.mode {
            Mode::Backup { zip } => {
                let saved = reference_services::protection::backup(
                    || {
                        SqliteStore::open_existing(db)?.full_backup_reviewed(
                            target,
                            &self.review,
                            progress,
                        )
                    },
                    || SqliteStore::verify_backup(target).map(|stats| (stats.partial, stats)),
                    |stats| backups::record_full(db, target, &stats),
                    zip.then_some(|| {
                        SqliteStore::export_backup_zip(target, &target.with_added_extension("zip"))
                            .map(|_| ())
                    }),
                )?;
                let mut done = snapshot(
                    saved.report,
                    if saved.partial {
                        "partial-saved"
                    } else {
                        "saved"
                    },
                );
                if saved.history_failed {
                    done.message.push_str(text("history-failed"));
                }
                if let Some(zipped) = saved.archive {
                    done.message
                        .push_str(text(if zipped { "zip-saved" } else { "zip-failed" }));
                }
                Ok(done)
            }
            Mode::Restore { source, options } => {
                let options = options.for_storage(allow_partial);
                let report = backups::restore(db, source, target, &options, &self.review)?;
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
