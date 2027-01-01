//! Compare the actual staged result with what the user reviewed. This type is
//! not serialized: a manifest or a count alone never authorizes omissions.

use std::path::Path;

use crate::backup::{BackupStats, RestoreOptions, catalog::Pdf};
use crate::{Result, SqliteStore, StorageError::Snapshot};

use reference_domain::backup::{MissingPdf, Review};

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

/// A preflight issued by the store after inspecting the actual files.
#[derive(Clone, PartialEq, Eq)]
pub struct BackupReview(Review<BackupStats>);

impl BackupReview {
    /// Counts and space estimate shown before confirmation.
    pub fn stats(&self) -> &BackupStats {
        &self.0.stats
    }

    /// Bytes needed for PDF copies at the destination.
    pub fn copy_bytes(&self) -> u64 {
        self.0.copy_bytes(self.0.stats.bytes)
    }

    /// All omitted attachments in work and attachment ID order.
    pub fn missing(&self) -> &[MissingPdf] {
        &self.0.missing
    }

    pub(super) fn backup(stats: &BackupStats, pdfs: &[Pdf]) -> Self {
        let mut stats = stats.clone();
        // A new backup is naturally written later than the preflight. Keep
        // timestamps for restores because they identify the chosen generation.
        stats.created = 0;
        let missing = pdfs
            .iter()
            .filter(|pdf| pdf.bytes.is_none())
            .map(MissingPdf::from)
            .collect();
        Self(Review::backup(stats, missing))
    }

    pub(super) fn restore(
        source: &Path,
        options: &RestoreOptions,
        stats: BackupStats,
        missing: Vec<MissingPdf>,
        linked: Vec<(i64, u64)>,
    ) -> Result<Self> {
        Ok(Self(Review::restore(
            SqliteStore::backup_identity(source)?,
            options.clone(),
            stats,
            missing,
            linked,
        )))
    }

    pub(super) fn permitted(&self, allow_partial: bool) -> bool {
        self.0.permitted(allow_partial)
    }

    pub(super) fn confirm(&self, result: &Self) -> Result<()> {
        if !self.0.accepts(&result.0, self.0.stats.missing) {
            return Err(Snapshot);
        }
        Ok(())
    }
}
