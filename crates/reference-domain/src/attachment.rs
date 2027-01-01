//! Selection policy for local papers, independent of filesystem access.
use crate::{CitationKey, ReferenceId};
use std::path::PathBuf;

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

impl AttachmentRole {
    /// Imports designate the first source slot as primary even when its file is missing.
    pub fn imported(slot: usize) -> Self {
        if slot == 0 {
            Self::Main
        } else {
            Self::Supplement
        }
    }
}

/// A source that may supply verified PDF bytes during library recovery.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RecoverySource {
    /// Reconnect the external file after explicit permission and digest verification.
    Original,
    /// Recover the managed copy inside this backup.
    Archive,
    /// Find matching bytes in verified recovery sources.
    Rescue,
}

/// Prefer approved external links. Automatic generations store sizes without
/// bytes, so their recorded sizes never make them a source of managed copies.
pub fn recovery_sources(
    relink: bool,
    external: bool,
    automatic: bool,
    recorded: bool,
) -> impl Iterator<Item = RecoverySource> {
    let copy = if !automatic && recorded {
        RecoverySource::Archive
    } else {
        RecoverySource::Rescue
    };
    (relink && external)
        .then_some(RecoverySource::Original)
        .into_iter()
        .chain([copy])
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

/// One external or missing file to review before preserving the library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachmentReview {
    /// Citation key of the owning work.
    pub citation_key: CitationKey,
    /// Trashed works are included in library backups.
    pub in_trash: bool,
    /// Association with the current availability of its file.
    pub file: Attachment,
}

/// File status at the time of an explicit check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachmentHealth {
    /// File contents match the digest in the library.
    Verified,
    /// Imported without a resolved file.
    Unresolved,
    /// No safe readable regular file at the recorded location.
    Unavailable,
    /// Readable file with different contents.
    Changed,
}

/// Result of a search for a missing external file in a user-selected folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttachmentMatch {
    /// No search requested or the association is ineligible for batch repair.
    NotSearched,
    /// No matching file found.
    Absent,
    /// More than one file has the expected digest.
    Ambiguous,
    /// Exactly one safe PDF matches the recorded SHA-256.
    Unique(PathBuf),
}

impl Attachment {
    /// Replacing recorded bytes or accepting edits to a managed copy needs consent.
    pub fn relink_requires_confirmation(&self, previous: Option<&str>, candidate: &str) -> bool {
        let expected = self.sha256.as_deref();
        expected.is_some_and(|value| value != candidate)
            || previous.is_some_and(|value| Some(value) != expected)
    }

    /// A changed managed copy stays attached as a separate non-primary file.
    pub fn preserve_on_relink(&self, previous: Option<&str>, candidate: &str) -> bool {
        self.mode == AttachmentMode::Managed
            && previous.is_some()
            && self.relink_requires_confirmation(previous, candidate)
    }
}

impl AttachmentReview {
    /// Only missing external links on active records may be repaired in bulk.
    pub fn repair_digest(&self) -> Option<&str> {
        if self.in_trash || self.file.mode != AttachmentMode::External || !self.file.missing {
            return None;
        }
        self.file.sha256.as_deref()
    }
}

impl AttachmentMatch {
    /// A second file with matching bytes makes the proposal ambiguous.
    pub fn observe(&mut self, path: PathBuf) {
        *self = if *self == Self::Absent {
            Self::Unique(path)
        } else {
            Self::Ambiguous
        };
    }
}

/// Whether this snapshot describes an available PDF.
pub fn can_open(file: &Attachment) -> bool {
    !file.missing
        && file
            .path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

/// A single non-main attachment is unambiguous. Otherwise let the user
/// choose the file in the manager unless there is exactly one main PDF.
pub fn preferred_pdf(items: &[Attachment]) -> Option<&Attachment> {
    let item = match items {
        [only] => only,
        _ => {
            let mut mains = items
                .iter()
                .filter(|item| item.role == AttachmentRole::Main);
            let main = mains.next()?;
            if mains.next().is_some() {
                return None;
            }
            main
        }
    };
    can_open(item).then_some(item)
}

/// Assign the first PDF as primary, then append supplements.
pub fn default_role(items: &[Attachment]) -> AttachmentRole {
    if items.iter().any(|file| file.role == AttachmentRole::Main) {
        AttachmentRole::Supplement
    } else {
        AttachmentRole::Main
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_substitute_a_supplement_for_an_unavailable_or_ambiguous_primary() {
        let mut main = Attachment {
            id: 1,
            work_id: ReferenceId(1),
            name: "paper.pdf".into(),
            original_name: "paper.pdf".into(),
            path: "paper.PDF".into(),
            role: AttachmentRole::Main,
            mode: AttachmentMode::Managed,
            missing: false,
            sha256: None,
        };
        let mut other = main.clone();
        other.id = 2;
        other.role = AttachmentRole::Supplement;
        assert_eq!(preferred_pdf(std::slice::from_ref(&other)), Some(&other));
        assert_eq!(preferred_pdf(&[other.clone(), main.clone()]), Some(&main));
        assert!(preferred_pdf(&[main.clone(), main.clone()]).is_none());
        main.missing = true;
        assert!(preferred_pdf(&[other, main]).is_none());
    }
}
