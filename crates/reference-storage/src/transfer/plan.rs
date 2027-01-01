//! Confirmed source, destination, row decisions and original retry positions.
use super::{target, target::read_only};
use crate::{Result, StorageError, attachments::CopyReceipt};
use reference_application::transfer::{Format, ImportedRecord, Parser};
use reference_domain::Reference;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) const CONFLICT: StorageError = StorageError::InvalidField(StorageError::STALE_IMPORT);

pub use reference_application::transfer::{Action, Status};

/// One editable decision in a read-only preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewRow {
    /// Original record and structured fields.
    pub record: ImportedRecord,
    /// Match at preview time.
    pub status: Status,
    /// Current bibliography for comparison.
    pub existing: Option<Reference>,
    /// Proposed citation key.
    pub key: String,
    /// Unavailable or untrusted attachment paths.
    pub missing: usize,
    pub(super) pdfs: Vec<Option<String>>,
    // Preserve the database match before in-file duplicate and key checks.
    pub(super) matched: Status,
    pub(super) merged: Option<(String, i64)>,
    pub(super) verified: bool,
    pub(super) conflict: bool,
    pub(super) associations: Option<String>,
    pub(super) origin: String,
    pub(super) fingerprint: String,
}

impl PreviewRow {
    /// Exact import history points at a record with a competing identifier.
    pub fn identifier_conflict(&self) -> bool {
        self.conflict
    }

    /// Original citation key when a user-approved consolidation is still active.
    pub fn merged_from(&self) -> Option<&str> {
        self.merged.as_ref().map(|(key, _)| key.as_str())
    }
}

// Keep downloaded bytes immutable for the local confirmation pass. Applying
// an import must neither fetch again nor depend on a temporary file.
#[derive(Clone, Debug)]
pub(super) enum Input {
    File(PathBuf),
    Download(Arc<[u8]>),
}

/// A source and its target snapshot. Changes invalidate confirmation.
#[derive(Clone, Debug)]
pub struct Preview {
    /// Records in input order.
    pub rows: Vec<PreviewRow>,
    pub(super) target: target::Target,
    pub(super) input: Input,
    pub(super) parser: Parser,
    pub(super) source: String,
    pub(super) root: Option<PathBuf>,
    pub(super) digest: String,
    pub(super) key_template: String,
    pub(super) pdf_template: String,
    pub(super) retry: Option<Continuation>,
    pub(super) approvals: HashSet<(usize, usize)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Continuation {
    pub(super) parent: i64,
    pub(super) rows: Vec<(usize, bool)>,
    pub(super) copies: Receipts,
}

pub(super) type Receipts = HashMap<(usize, usize), CopyReceipt>;

impl Preview {
    /// Check the destination read-only before any pre-import backup.
    /// Apply independently checks again on the actual write connection.
    pub fn check_destination(&self, path: &Path) -> Result<()> {
        self.target.check_file(path)?;
        let mut db = read_only(path)?;
        let tx = db.transaction()?;
        self.target.check(&tx)
    }
}

pub(super) fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(super) fn format_name(format: Format) -> &'static str {
    match format {
        Format::Nbib => "nbib",
        Format::Ris => "ris",
        Format::EndNoteXml => "endnote",
        Format::BibTex => "bibtex",
    }
}
