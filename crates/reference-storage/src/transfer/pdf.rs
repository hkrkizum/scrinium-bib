//! Fingerprint source files and compare them with the reviewed import.
use super::plan::Preview;
use crate::attachments::{checked_pdf, relative_source};
use crate::{Result, StorageError};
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

pub(super) fn fingerprint(root: Option<&Path>, input: &str) -> Option<String> {
    let (_, path) = relative_source(root?, &attachment_path(input)?).ok()?;
    checked_pdf(&path).ok()
}

impl Preview {
    pub(super) fn check_pdfs(&self, current: &Preview) -> Result<()> {
        for (row, (prior, fresh)) in self.rows.iter().zip(&current.rows).enumerate() {
            if let Some(slot) = prior.pdfs.iter().zip(&fresh.pdfs).position(|(a, b)| a != b) {
                return Err(StorageError::ImportAttachmentChanged { row, slot });
            }
        }
        Ok(())
    }
}
