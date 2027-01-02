//! A relink binds the displayed row to both reviewed files. Existing managed
//! bytes are never unlinked: even a late save by an external editor remains
//! reachable in the library after the transaction commits.
use super::{
    paths::{file_name, local_entry, local_path, reject_owned_source, source_stamp},
    records::{Attachment, AttachmentMode, load, require_active},
    staging::{checked_pdf, digest},
};
use crate::{Result, SqliteStore, StorageError, StorageError::Attachment as Invalid};
use rusqlite::{Transaction, params};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

/// The files and association examined before choosing whether to replace a PDF.
#[derive(Clone)]
pub struct RelinkReview {
    item: Attachment,
    pub(super) source: PathBuf,
    pub(super) previous: Option<String>,
    damaged: bool,
    pub(super) candidate: String,
}

impl RelinkReview {
    /// Original attachment as displayed before the file picker opened.
    pub fn original(&self) -> &Attachment {
        &self.item
    }

    /// Replacing recorded bytes or acknowledging an external edit requires consent.
    pub fn requires_confirmation(&self) -> bool {
        self.item
            .relink_requires_confirmation(self.previous.as_deref(), &self.candidate)
    }

    /// The managed copy lacks even the minimum PDF signature. Preserve all
    /// available bytes without treating them as a usable replacement PDF.
    pub fn damaged(&self) -> bool {
        self.damaged
    }

    /// A previous managed copy will remain attached as an additional file.
    pub fn preserves_copy(&self) -> bool {
        self.item
            .preserve_on_relink(self.previous.as_deref(), &self.candidate)
    }

    // Called after staging, with no SQLite transaction spanning the read.
    pub(super) fn check_previous(&self) -> Result<()> {
        if let Some(hash) = &self.previous
            && previous_copy(&self.item.path)?.0 != *hash
        {
            return Err(StorageError::AttachmentHashMismatch);
        }
        Ok(())
    }

    // The replacement has taken over the original row and freed its managed
    // path. Keep the previous file under a second, non-primary row atomically.
    pub(super) fn keep_previous(&self, tx: &Transaction<'_>) -> Result<()> {
        if !self.preserves_copy() {
            return Ok(());
        }
        let token = file_name(&self.item.path)?;
        let prefix = if self.damaged { "damaged" } else { "previous" };
        let label = format!("{prefix}-{}-{}", self.item.id, self.item.name);
        let id = tx.query_row(
            "INSERT INTO attachments(work_id,role,mode,name,path,sha256)
             VALUES(?1,'other','managed',?2,?3,?4) RETURNING id",
            params![self.item.work_id.0, label, token, self.previous],
            |row| row.get::<_, i64>(0),
        )?;
        tx.execute(
            "UPDATE attachments SET origin=?1 WHERE id=?2",
            params![format!(":manual:{id}:{}", self.item.original_name), id],
        )?;
        Ok(())
    }
}

// A list row treats read errors and unsafe links as unavailable. For
// replacement only a genuinely absent managed file may be treated as lost.
pub(super) fn check_original(db: &rusqlite::Connection, item: &Attachment) -> Result<()> {
    if load(db, item.id)? != *item
        || (item.mode == AttachmentMode::Managed
            && item.missing
            && !item.path.as_os_str().is_empty()
            && local_entry(&item.path)?.is_some())
    {
        return Err(Invalid);
    }
    Ok(())
}

fn previous_copy(path: &Path) -> Result<(String, bool)> {
    let stamp = source_stamp(path)?;
    let mut header = [0; 5];
    if stamp.1 >= header.len() as u64 {
        File::open(path)?.read_exact(&mut header)?;
    }
    let sha = digest(path)?;
    if source_stamp(path)? != stamp {
        return Err(Invalid);
    }
    Ok((sha, &header != b"%PDF-"))
}

impl SqliteStore {
    /// Inspect the current PDF and candidate without changing either one.
    pub fn review_relink(&self, item: &Attachment, path: impl AsRef<Path>) -> Result<RelinkReview> {
        let path = path.as_ref();
        local_path(path)?;
        if !self.file.matches(&self.db) {
            return Err(Invalid);
        }
        require_active(&self.db, item.work_id)?;
        check_original(&self.db, item)?;
        let source = std::path::absolute(path)?;
        reject_owned_source(&self.db, &source_stamp(&source)?.0)?;
        let (previous, damaged) = if !item.missing && item.mode == AttachmentMode::Managed {
            let (bytes, damaged) = previous_copy(&item.path)?;
            (Some(bytes), damaged)
        } else {
            (None, false)
        };
        Ok(RelinkReview {
            item: item.clone(),
            candidate: checked_pdf(&source)?,
            source,
            previous,
            damaged,
        })
    }

    /// Save the exact managed version reviewed by the user without replacing
    /// any file or changing the association.
    pub fn save_previous_pdf(&self, review: &RelinkReview, target: &Path) -> Result<()> {
        local_path(target)?;
        require_active(&self.db, review.item.work_id)?;
        if !self.file.matches(&self.db)
            || !review.preserves_copy()
            || !target
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
            || load(&self.db, review.item.id)? != review.item
        {
            return Err(Invalid);
        }
        let parent = target.parent().ok_or(Invalid)?.canonicalize()?;
        reject_owned_source(&self.db, &parent)?;
        let mut tmp = tempfile::NamedTempFile::new_in(&parent)?;
        let original = &review.item.path;
        source_stamp(original)?;
        std::io::copy(&mut File::open(original)?, &mut tmp)?;
        tmp.as_file().sync_all()?;
        if Some(digest(tmp.path())?) != review.previous {
            return Err(StorageError::AttachmentHashMismatch);
        }
        require_active(&self.db, review.item.work_id)?;
        check_original(&self.db, &review.item)?;
        tmp.persist_noclobber(parent.join(file_name(target)?))
            .map_err(|err| err.error)?;
        Ok(())
    }
}
