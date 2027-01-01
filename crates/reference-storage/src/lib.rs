//! SQLite storage for a local reference library.

/// Validate advanced search expressions and exchange editable conditions.
pub mod advanced;
mod appraisal;
mod attachments;
mod backup;
mod connection;
pub mod duplicates;
mod exports;
mod index;
mod labels;
mod lineage;
mod metadata;
mod migration;
/// Portable citation keys and attachment naming.
pub mod naming;
mod pdf_index;
mod predicates;
mod records;
mod research;
mod review;
mod schema;
mod search;
mod snapshot;
mod sort;
mod sort_keys;
mod store;
/// Rebuildable lexical statistics for research searches.
pub mod terms;
/// Preview, apply and audit local bibliographic file imports.
pub mod transfer;
mod trash;
/// Per-library, resumable embedding cache.
pub mod vectors;
mod viewport;
mod word;
mod worksheet;
mod writers;

pub use crate::attachments::{
    Attachment, AttachmentMode, AttachmentReview, AttachmentRole, RelinkReview,
};
pub use crate::attachments::{AttachmentAudit, AttachmentHealth, AttachmentMatch};
pub use crate::backup::{BackupReport, BackupReview, BackupStats, MissingPdf, RestoreOptions};
pub use crate::pdf_index::{
    PdfHit, PdfMatches, PdfSource, PdfState, REVISION as PDF_INDEX_REVISION,
};
pub(crate) use crate::store::Result;
pub use crate::store::{LibraryFile, SqliteStore, StorageError};
