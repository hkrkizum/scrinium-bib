//! Compare the actual staged result with what the user reviewed. This type is
//! not serialized: a manifest or a count alone never authorizes omissions.

use std::path::Path;

use crate::backup::{BackupStats, RestoreOptions, catalog::Pdf, snapshot::Archive};
use crate::{Result, SqliteStore, StorageError::Snapshot};

/// An attachment that will be left unresolved by a manual operation.
#[derive(Clone, PartialEq, Eq)]
pub struct MissingPdf {
    /// Library-local work ID.
    pub work_id: i64,
    /// Library-local attachment ID.
    pub id: i64,
    /// Display name, without the stored absolute source path.
    pub name: String,
    /// Expected digest, absent only for an unresolved import.
    pub sha256: Option<String>,
}

impl From<&Pdf> for MissingPdf {
    fn from(pdf: &Pdf) -> Self {
        Self {
            work_id: pdf.work,
            id: pdf.id,
            name: pdf.name.clone(),
            sha256: pdf.sha256.clone(),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Origin {
    Backup,
    Restore {
        archive: String,
        options: RestoreOptions,
        linked: Vec<(i64, u64)>,
    },
}

/// An immutable preflight bound to a source, its contents and PDF decisions.
#[derive(Clone, PartialEq, Eq)]
pub struct BackupReview {
    stats: BackupStats,
    missing: Vec<MissingPdf>,
    origin: Origin,
}

impl BackupReview {
    /// Counts and space estimate shown before confirmation.
    pub fn stats(&self) -> &BackupStats {
        &self.stats
    }

    /// Bytes needed for PDF copies at the destination.
    pub fn copy_bytes(&self) -> u64 {
        match &self.origin {
            Origin::Backup => self.stats.bytes,
            Origin::Restore { linked, .. } => linked
                .iter()
                .fold(self.stats.bytes, |n, (_, size)| n.saturating_sub(*size)),
        }
    }

    /// All omitted attachments in work and attachment ID order.
    pub fn missing(&self) -> &[MissingPdf] {
        &self.missing
    }

    pub(super) fn backup(archive: &Archive) -> Self {
        let mut stats = archive.stats.clone();
        // A new backup is naturally written later than the preflight. Keep
        // timestamps for restores because they identify the chosen generation.
        stats.created = 0;
        let missing = archive
            .attachments
            .iter()
            .filter(|pdf| pdf.bytes.is_none())
            .map(MissingPdf::from)
            .collect();
        Self {
            stats,
            missing,
            origin: Origin::Backup,
        }
    }

    pub(super) fn restore(
        source: &Path,
        options: &RestoreOptions,
        stats: BackupStats,
        missing: Vec<MissingPdf>,
        linked: Vec<(i64, u64)>,
    ) -> Result<Self> {
        let mut options = options.clone();
        // This flag grants permission to use the reviewed set; it cannot
        // change the recovery strategy.
        options.allow_partial = false;
        let origin = Origin::Restore {
            archive: SqliteStore::backup_identity(source)?,
            options,
            linked,
        };
        Ok(Self {
            stats,
            missing,
            origin,
        })
    }

    pub(super) fn confirm(&self, result: &Self) -> Result<()> {
        if self != result || self.stats.missing != self.missing.len() as u64 {
            return Err(Snapshot);
        }
        Ok(())
    }
}
