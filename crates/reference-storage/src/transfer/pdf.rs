//! Fingerprint source files and compare them with the reviewed import.
use super::plan::{CONFLICT, Preview, PreviewRow};
use crate::attachments::{checked_pdf_while, relative_source};
use crate::{Result, StorageError};
use reference_domain::transfer::{FileAction, file_action};
use std::path::{Path, PathBuf};

// EndNote encodes managed PDF filenames as internal-pdf://folder/name.pdf.
// Decode before the attachment boundary checks for path traversal.
pub(super) fn attachment_path(input: &str) -> Option<PathBuf> {
    let Some(s) = input.strip_prefix("internal-pdf://") else {
        return Some(input.into());
    };
    let mut bytes = Vec::new();
    let mut iter = s.bytes();
    while let Some(b) = iter.next() {
        if b == b'%' {
            let a = char::from(iter.next()?).to_digit(16)?;
            let b = char::from(iter.next()?).to_digit(16)?;
            bytes.push((a * 16 + b) as u8);
        } else {
            bytes.push(b)
        }
    }
    Some(String::from_utf8(bytes).ok()?.into())
}

pub(super) fn fingerprint(
    root: Option<&Path>,
    input: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Option<String> {
    let (_, path) = relative_source(root?, &attachment_path(input)?).ok()?;
    checked_pdf_while(&path, cancel).ok()
}

impl Preview {
    /// A new PDF for a conflicting record requires its own explicit consent.
    /// Receipts can only verify an existing copy, never authorize a replacement.
    pub fn requires_approval(&self, row: usize, slot: usize) -> bool {
        self.rows.get(row).is_some_and(|item| {
            file_action(
                item.identifier_conflict(),
                item.pdfs.get(slot).is_some_and(Option::is_some),
                self.prior_copy(row, slot).is_some(),
                false,
            ) == FileAction::Hold
        })
    }

    /// Return the decision for this exact preview slot.
    pub fn attachment_approved(&self, row: usize, slot: usize) -> bool {
        self.approvals.contains(&(row, slot))
    }

    /// Approve or revoke one source PDF for the displayed local record.
    pub fn approve_attachment(&mut self, row: usize, slot: usize, approve: bool) -> Result<()> {
        if !self.requires_approval(row, slot) {
            return Err(CONFLICT);
        }
        if approve {
            self.approvals.insert((row, slot));
        } else {
            self.approvals.remove(&(row, slot));
        }
        Ok(())
    }

    /// Forget approvals for a row when the user chooses to skip it.
    pub fn clear_row_approvals(&mut self, row: usize) {
        self.approvals.retain(|&(index, _)| index != row);
    }

    /// Discard individual approvals when resetting the preview.
    pub fn clear_approvals(&mut self) {
        self.approvals.clear();
    }

    pub(super) fn check_row(&self, row: usize, fresh: &PreviewRow) -> Result<()> {
        let prior = self.rows.get(row).ok_or(CONFLICT)?;
        if let Some(slot) = prior.pdfs.iter().zip(&fresh.pdfs).position(|(a, b)| a != b) {
            return Err(StorageError::ImportAttachmentChanged { row, slot });
        }
        if prior != fresh {
            return Err(CONFLICT);
        }
        Ok(())
    }
}
