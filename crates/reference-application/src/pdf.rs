//! Data exchanged with PDF readers, search services and attachment adapters.
use reference_domain::ReferenceId;
use std::{ops::Range, path::PathBuf};

/// Purpose of a PDF within a work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachmentRole {
    /// Main article.
    Main,
    /// Related appendix or data.
    Supplement,
    /// Other material.
    Other,
}

/// Whether the library owns the copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachmentMode {
    /// Copy into the library.
    Managed,
    /// Keep the original file in place.
    External,
}

/// Metadata and current availability of one attachment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    /// Stable identity, including after relinking.
    pub id: i64,
    /// Parent work.
    pub work_id: ReferenceId,
    /// User-facing filename.
    pub name: String,
    /// Filename at the time of attachment, before applying the naming rule.
    pub original_name: String,
    /// Publication role.
    pub role: AttachmentRole,
    /// Ownership.
    pub mode: AttachmentMode,
    /// Resolved local file, empty for an unresolved import.
    pub path: PathBuf,
    /// No usable local file is available.
    pub missing: bool,
    /// SHA-256 when last copied or linked, even after partial recovery.
    pub sha256: Option<String>,
}

/// Bump on changes to glyph ordering, page extraction or text normalization.
pub const PDF_INDEX_REVISION: i64 = 1;

/// Coverage for the bytes found at the current attachment location.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfState {
    /// New or replaced document.
    Pending,
    /// Extraction started but has not completed. Safe to retry.
    Processing,
    /// At least one searchable page.
    Ready,
    /// A password is required.
    Protected,
    /// Extraction succeeded without searchable characters.
    NoText,
    /// No accessible local file.
    Missing,
    /// Extraction or validation failed.
    Failed,
}

/// Observed version for scheduling differential background extraction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfSource {
    /// Parent work title.
    pub title: String,
    /// Current attachment association.
    pub attachment: Attachment,
    /// Current bytes, independent of the digest recorded at attachment time.
    pub sha256: Option<String>,
    /// Coverage of this version.
    pub state: PdfState,
    /// Number of physical pages in this extraction.
    pub pages: usize,
    /// Pages with no text in this extraction.
    pub blank_pages: usize,
}

/// One exact occurrence mapped back to the original PDF text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfHit {
    /// Owning work.
    pub work_id: ReferenceId,
    /// Parent work title.
    pub title: String,
    /// Stable attachment ID.
    pub attachment_id: i64,
    /// Displayed filename.
    pub name: String,
    /// Indexed document revision.
    pub sha256: String,
    /// One-based physical page.
    pub page: usize,
    /// Half-open Unicode scalar positions in the raw page.
    pub range: Range<usize>,
    /// Context surrounding the match.
    pub excerpt: String,
    /// Exact text of the match before normalization.
    pub quote: String,
}

impl PdfHit {
    /// Merge reasons only when they point to the same range of one PDF revision.
    pub fn same_passage(&self, other: &Self) -> bool {
        self.work_id == other.work_id
            && self.attachment_id == other.attachment_id
            && self.sha256 == other.sha256
            && self.page == other.page
            && self.range == other.range
    }
}

/// A literal search and the coverage verified for that search.
#[derive(Debug, Default)]
pub struct PdfMatches {
    /// Current state of every file in the requested scope.
    pub files: Vec<PdfSource>,
    /// Only matches from the exact ready versions listed above.
    pub hits: Vec<PdfHit>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_evidence_combines_only_the_same_passage() {
        let hit = PdfHit {
            work_id: ReferenceId(7),
            title: "Paper".into(),
            attachment_id: 1,
            name: "a.pdf".into(),
            sha256: "rev".into(),
            page: 8,
            range: 14..72,
            excerpt: String::new(),
            quote: String::new(),
        };
        assert!(hit.same_passage(&hit));
        for other in [
            PdfHit {
                range: 14..73,
                ..hit.clone()
            },
            PdfHit {
                range: 71..95,
                ..hit.clone()
            },
            PdfHit {
                range: 84..95,
                ..hit.clone()
            },
            PdfHit {
                page: 9,
                ..hit.clone()
            },
            PdfHit {
                attachment_id: 2,
                ..hit.clone()
            },
            PdfHit {
                sha256: "other".into(),
                ..hit.clone()
            },
        ] {
            assert!(!hit.same_passage(&other));
        }
    }
}
