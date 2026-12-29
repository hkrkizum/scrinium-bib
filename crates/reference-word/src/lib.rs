//! Bibliography records and native field codes for saved Word documents.

pub mod field;
pub mod protocol;
pub mod xml;

use reference_domain::ReferenceId;

/// A library-scoped work and the exact version of its Word metadata.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Record {
    /// Stable identity of the originating library.
    pub library_id: String,
    /// Internal identifier, independent of citation keys.
    pub reference_id: ReferenceId,
    /// Fingerprint of normalized source metadata, excluding the Word tag.
    pub fingerprint: String,
}

/// One entry in the saved document.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Source {
    /// The spelling used by Word.
    pub tag: String,
    /// Last confirmed binding for this document. Never infer ownership from a prefix.
    pub managed: Option<Record>,
    /// Current Word metadata fingerprint, independently read from the source.
    pub fingerprint: String,
}

impl Record {
    fn key(&self) -> (&str, ReferenceId) {
        (&self.library_id, self.reference_id)
    }
}

/// Why a saved citation or source could not be interpreted safely.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Blocked {
    /// Unsupported field structure.
    UnsupportedFields,
    /// Duplicate, malformed or ambiguous mapping.
    AmbiguousSource,
    /// No managed source for a citation.
    MissingSource,
    /// Saved metadata differs from the last confirmed binding.
    SourceChanged,
}
