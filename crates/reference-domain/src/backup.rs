//! Verified attachment coverage and scope of partial backup consent.
use std::path::PathBuf;

/// Recovery sources and explicit exceptions to complete managed recovery.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RestoreOptions {
    /// Live library database whose PDF files may be used.
    pub library: Option<PathBuf>,
    /// Another full backup containing matching PDFs.
    pub rescue: Option<PathBuf>,
    /// Keep verified original external links instead of making managed copies.
    pub relink: bool,
    /// Retain unresolved attachments when their bytes cannot be recovered.
    pub allow_partial: bool,
}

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
pub struct Review<S> {
    /// Statistics and identity of the inspected image.
    pub stats: S,
    /// Omitted attachments in stable order.
    pub missing: Vec<MissingPdf>,
    origin: Origin,
}

impl<S: PartialEq> Review<S> {
    /// Capture a manual backup plan.
    pub fn backup(stats: S, missing: Vec<MissingPdf>) -> Self {
        Self {
            stats,
            missing,
            origin: Origin::Backup,
        }
    }

    /// Capture a restore strategy independently of the eventual consent.
    pub fn restore(
        archive: String,
        mut options: RestoreOptions,
        stats: S,
        missing: Vec<MissingPdf>,
        linked: Vec<(i64, u64)>,
    ) -> Self {
        options.allow_partial = false;
        Self {
            stats,
            missing,
            origin: Origin::Restore {
                archive,
                options,
                linked,
            },
        }
    }

    /// Count only bytes to be copied, excluding verified external links.
    pub fn copy_bytes(&self, total: u64) -> u64 {
        match &self.origin {
            Origin::Backup => total,
            Origin::Restore { linked, .. } => linked
                .iter()
                .fold(total, |n, (_, size)| n.saturating_sub(*size)),
        }
    }

    /// Require the exact identities, recovery choices and declared omission count.
    pub fn accepts(&self, result: &Self, declared: u64) -> bool {
        self == result && declared == self.missing.len() as u64
    }

    /// An incomplete plan needs explicit approval.
    pub fn permitted(&self, allow_partial: bool) -> bool {
        allow_partial || self.missing.is_empty()
    }
}

/// Which attachments count towards the operation's coverage.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CoverageKind {
    /// File metadata only.
    Estimate,
    /// Preserve expected hashes even for unavailable files.
    Automatic,
    /// Record hashes of actual copies.
    Manual,
    /// Count only recovered files as managed or external.
    Restore,
}

/// PDF counts for a snapshot, restore or space estimate.
#[derive(Default)]
pub struct Coverage {
    /// Associations managed by the library.
    pub managed: u64,
    /// Associations linked to external files.
    pub external: u64,
    /// Total available bytes.
    pub bytes: u64,
    /// Unavailable PDFs.
    pub missing: u64,
    /// Known hashes in attachment order.
    pub pdf_hashes: Vec<String>,
    /// Corresponding lengths, zero where unknown.
    pub pdf_sizes: Vec<u64>,
}

impl Coverage {
    /// Add one association. Reject size overflow before mutating any counts.
    pub fn record(
        &mut self,
        kind: CoverageKind,
        external: bool,
        bytes: Option<u64>,
        digest: Option<&str>,
    ) -> Option<()> {
        if let Some(size) = bytes {
            self.bytes = self.bytes.checked_add(size)?;
        } else {
            self.missing += 1;
        }
        if kind != CoverageKind::Restore || bytes.is_some() {
            if external {
                self.external += 1;
            } else {
                self.managed += 1;
            }
        }
        if let Some(hash) = digest
            && (bytes.is_some() || matches!(kind, CoverageKind::Estimate | CoverageKind::Automatic))
        {
            self.pdf_hashes.push(hash.to_owned());
            self.pdf_sizes.push(bytes.unwrap_or_default());
        }
        Some(())
    }

    /// A restore preserves the source manifest's partial flag.
    pub fn partial(&self, kind: CoverageKind, source_partial: bool) -> bool {
        match kind {
            CoverageKind::Manual => self.missing > 0,
            CoverageKind::Restore => source_partial,
            CoverageKind::Automatic | CoverageKind::Estimate => false,
        }
    }
}
