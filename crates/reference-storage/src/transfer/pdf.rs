//! Keep approved PDF bytes and identities independent of the library writer.
use super::{Preview, Result, StorageError, attachment_path};
use crate::attachments::{checked_pdf, relative_source};
use rusqlite::Transaction;
use std::{path::Path, sync::atomic::AtomicBool};

pub(super) fn fingerprint(root: Option<&Path>, input: &str) -> Option<String> {
    let (_, path) = relative_source(root?, &attachment_path(input)?).ok()?;
    checked_pdf(&path).ok()
}

pub(crate) struct PdfReview<'a> {
    pub(super) plan: &'a Preview,
    pub(super) row: usize,
    pub(super) slot: usize,
    pub(crate) cancel: &'a AtomicBool,
}

impl PdfReview<'_> {
    pub(crate) fn template(&self) -> &str {
        &self.plan.pdf_template
    }

    pub(crate) fn check_target(&self, tx: &Transaction<'_>) -> Result<()> {
        self.plan.target.check(tx)
    }

    pub(crate) fn approved(&self) -> Option<&str> {
        self.plan.rows[self.row].pdfs[self.slot].as_deref()
    }

    pub(crate) fn confirms_copy(&self, item: &crate::Attachment) -> bool {
        self.plan
            .prior_copy(self.row, self.slot)
            .is_some_and(|r| r.matches(item))
    }

    pub(crate) fn changed(&self) -> StorageError {
        StorageError::ImportAttachmentChanged {
            row: self.row,
            slot: self.slot,
        }
    }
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
