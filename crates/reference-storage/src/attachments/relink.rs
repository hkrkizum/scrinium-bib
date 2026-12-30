//! A relink binds the displayed row to both reviewed files. Existing managed
//! bytes are never unlinked: even a late save by an external editor remains
//! reachable in the library after the transaction commits.
use super::{
    Attachment, AttachmentMode, Change, Invalid, Result, SqliteStore, StorageError, UNINTERRUPTED,
    checked_pdf, digest, file_name, load, local_entry, local_path, reject_owned_source,
    require_active, source_stamp,
};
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
    source: PathBuf,
    previous: Option<String>,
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
        let expected = self.item.sha256.as_ref();
        expected.is_some_and(|value| value != &self.candidate)
            || self
                .previous
                .as_ref()
                .is_some_and(|value| Some(value) != expected)
    }

    /// The managed copy lacks even the minimum PDF signature. Preserve all
    /// available bytes without treating them as a usable replacement PDF.
    pub fn damaged(&self) -> bool {
        self.damaged
    }

    /// A previous managed copy will remain attached as an additional file.
    pub fn preserves_copy(&self) -> bool {
        self.item.mode == AttachmentMode::Managed
            && self.previous.is_some()
            && self.requires_confirmation()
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
        if !review.preserves_copy()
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
        tmp.persist_noclobber(parent.join(file_name(target)?))
            .map_err(|err| err.error)?;
        Ok(())
    }

    /// Reconnect only matching bytes or a previously unresolved import.
    pub fn relink_attachment(&mut self, id: i64, path: impl AsRef<Path>) -> Result<Attachment> {
        let item = load(&self.db, id)?;
        self.relink_if_unchanged(&item, path)
    }

    /// Reject external edits or different PDFs until explicitly reviewed.
    pub fn relink_if_unchanged(
        &mut self,
        item: &Attachment,
        path: impl AsRef<Path>,
    ) -> Result<Attachment> {
        let review = self.review_relink(item, path)?;
        if review.requires_confirmation() {
            return Err(StorageError::AttachmentHashMismatch);
        }
        self.relink_reviewed(&review)
    }

    /// Apply an approved replacement, preserving every existing managed file.
    pub fn relink_reviewed(&mut self, review: &RelinkReview) -> Result<Attachment> {
        let item = &review.item;
        if review.previous.is_some() && !review.requires_confirmation() {
            // Already a working managed copy of exactly the requested bytes.
            // Leave its path untouched, including any open editor handles.
            if self
                .review_relink(item, &review.source)?
                .requires_confirmation()
            {
                return Err(StorageError::AttachmentHashMismatch);
            }
            return Ok(item.clone());
        }
        self.change(Change {
            work: item.work_id,
            source: &review.source,
            role: item.role,
            mode: item.mode,
            origin: None,
            replacing: Some(review),
            import: None,
            template: "",
            cancel: &UNINTERRUPTED,
        })
    }
}
