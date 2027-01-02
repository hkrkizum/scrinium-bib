//! Attachment identities and paths remain independent of the input filename.

use std::{fs, io, path::Path, sync::atomic::AtomicBool};

use self::paths::{file_name, reject_owned_source, staging_dir, text, valid_token};
pub(super) use self::records::{load, read_attachment, require_active};
use self::staging::{Staged, UNINTERRUPTED, checkpoint};
use reference_application::Cleanup;
use reference_domain::{CitationKey, ReferenceId};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};

use crate::StorageError::Attachment as Invalid;
use crate::{Result, SqliteStore, StorageError, migration::check_schema};

mod audit;
pub(crate) mod missing;
mod paths;
mod records;
mod relink;
mod retire;
mod staging;
#[cfg(test)]
mod staging_tests;

pub use self::audit::{AttachmentAudit, AttachmentHealth, AttachmentMatch};
pub(super) use self::paths::{
    library_path, local_entry, local_path, managed_path, relative_source, source_stamp,
};
pub use self::records::{Attachment, AttachmentMode, AttachmentReview, AttachmentRole};
pub use self::relink::RelinkReview;
pub(super) use self::retire::queue_work;
use self::retire::{cleanup, remove_unused};
pub(super) use self::staging::{checked_pdf, checked_pdf_while, digest};

/// A writer lock excludes concurrent publishers while cleaning incomplete copies.
pub(super) fn recover(tx: &Transaction<'_>) -> Result<()> {
    missing::installed(tx)?;
    let pending = staging_dir(tx)?;
    if local_entry(&pending)?.is_some() {
        for entry in fs::read_dir(pending)? {
            let marker = entry?.path();
            let token = file_name(&marker)?;
            if valid_token(token) && local_entry(&marker)?.is_some_and(|meta| meta.is_dir()) {
                if staging::in_use(&marker)? {
                    continue;
                }
                let name = format!("{token}.pdf");
                if !remove_unused(tx, &name, None)? {
                    tx.execute(
                        "INSERT INTO attachment_cleanup VALUES(?1) ON CONFLICT DO NOTHING",
                        [name],
                    )?;
                    // Keep the marker too, in case the open transaction rolls back.
                    continue;
                }
                if let Err(e) = fs::remove_dir_all(marker)
                    && e.kind() != io::ErrorKind::NotFound
                {
                    return Err(e.into());
                }
            }
        }
    }
    cleanup(tx)
}

// Only the exact managed association recorded during an unfinished run
// can be reused without access to the source.
#[derive(Debug, PartialEq, Eq, Clone)]
pub(super) struct CopyReceipt {
    pub(super) id: i64,
    pub(super) sha: String,
}

impl CopyReceipt {
    fn matches(&self, old: &Attachment) -> bool {
        old.mode == AttachmentMode::Managed
            && old.id == self.id
            && old.sha256.as_deref() == Some(self.sha.as_str())
    }
}

// A single reviewed source. Keep the import plan outside the attachment
// writer and require the destination check on both writer transactions.
pub(super) struct Approval<'a> {
    pub(super) approved: Option<&'a str>,
    pub(super) prior: Option<&'a CopyReceipt>,
    pub(super) verify_only: bool,
    pub(super) check_target: &'a dyn Fn(&Transaction<'_>) -> Result<()>,
    pub(super) record_copy: &'a dyn Fn(&Transaction<'_>, CopyReceipt) -> Result<()>,
    pub(super) row: usize,
    pub(super) slot: usize,
    pub(super) template: &'a str,
    pub(super) cancel: &'a AtomicBool,
}

impl Approval<'_> {
    fn confirms_copy(&self, item: &Attachment) -> bool {
        self.prior.is_some_and(|r| r.matches(item))
    }

    fn changed(&self) -> StorageError {
        StorageError::ImportAttachmentChanged {
            row: self.row,
            slot: self.slot,
        }
    }
}

struct Change<'a> {
    work: ReferenceId,
    source: &'a Path,
    role: AttachmentRole,
    mode: AttachmentMode,
    origin: Option<&'a str>,
    replacing: Option<&'a RelinkReview>,
    import: Option<&'a Approval<'a>>,
    template: &'a str,
    cancel: &'a AtomicBool,
}

impl Change<'_> {
    fn writer<'db>(&self, db: &'db mut Connection) -> Result<Transaction<'db>> {
        let tx = crate::writers::foreground(db)?;
        check_schema(&tx, false)?;
        if let Some(review) = self.import {
            (review.check_target)(&tx)?;
        }
        Ok(tx)
    }

    fn prior(&self, db: &Connection) -> Result<Option<Attachment>> {
        require_active(db, self.work)?;
        if let Some(review) = self.replacing {
            let item = review.original();
            relink::check_original(db, item)?;
            return Ok(Some(item.clone()));
        }
        let Some(origin) = self.origin else {
            return Ok(None);
        };
        // Transfers infer main/supplement from list order. Preserve a matching
        // association across reordering, preferring the exact role for legacy
        // duplicates. Explicit role assignments still require an exact match.
        // The writer verifies both source and managed bytes before reuse.
        let id = db
            .query_row(
                "SELECT id FROM attachments WHERE work_id=?1 AND origin=?3
                 AND (role=?2 OR (?4 AND role IN ('main','supplement')))
                 ORDER BY role=?2 DESC LIMIT 1",
                params![
                    self.work.0,
                    records::role_code(self.role),
                    origin,
                    self.import.is_some()
                ],
                |row| row.get(0),
            )
            .optional()?;
        id.map(|id| load(db, id)).transpose()
    }
}

impl SqliteStore {
    /// Count managed files still queued for deletion after a committed change.
    /// Each subsequent library open retries validated entries.
    pub fn pending_attachment_cleanup(&self) -> Result<usize> {
        let count = self
            .db
            .query_row("SELECT count(*) FROM attachment_cleanup", [], |row| {
                row.get::<_, i64>(0)
            })?;
        usize::try_from(count).map_err(|_| Invalid)
    }

    /// Read the pending count without creating a database or retrying deletion.
    pub fn read_pending_attachment_cleanup(path: &Path) -> Result<usize> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Self::bind(db)?.pending_attachment_cleanup()
    }

    /// Read one work from a library already opened by the application.
    /// Selection changes must not create, upgrade, or recover library files.
    pub fn preview_attachments(
        path: impl AsRef<Path>,
        work: ReferenceId,
    ) -> Result<Vec<Attachment>> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Self::bind(db)?.attachments(work)
    }

    /// Check availability across the library in citation-key order. Include
    /// external targets even when present, to preflight collection into a full archive.
    pub fn attachment_review(&self) -> Result<Vec<AttachmentReview>> {
        self.review(false)
    }

    fn review(&self, include_all: bool) -> Result<Vec<AttachmentReview>> {
        let library = self.attachment_library()?;
        let digest = missing::digest_column(&self.db)?;
        let mut query = self.db.prepare(&format!(
            "SELECT a.work_id, a.name, a.role, a.mode, a.path, {digest},
                    a.id, w.citation_key, t.work_id IS NOT NULL, a.origin
             FROM attachments a JOIN works w ON w.id=a.work_id
             LEFT JOIN trash t ON t.work_id=w.id
             ORDER BY w.citation_key, a.id"
        ))?;
        let mut rows = query.query([])?;
        let mut review = Vec::new();
        while let Some(row) = rows.next()? {
            let file = read_attachment(&self.db, &library, row.get(6)?, row)?;
            if include_all || file.missing || file.mode == AttachmentMode::External {
                review.push(AttachmentReview {
                    citation_key: CitationKey::new(row.get::<_, String>(7)?).ok_or(Invalid)?,
                    in_trash: row.get(8)?,
                    file,
                });
            }
        }
        Ok(review)
    }

    /// List all associations, including missing files.
    pub fn attachments(&self, work: ReferenceId) -> Result<Vec<Attachment>> {
        let library = self.attachment_library()?;
        let digest = missing::digest_column(&self.db)?;
        let mut query = self.db.prepare(&format!(
            "SELECT work_id, name, role, mode, path, {digest}, id, origin
             FROM attachments a WHERE work_id=?1 ORDER BY id"
        ))?;
        let mut rows = query.query([work.0])?;
        let mut items = Vec::new();
        while let Some(row) = rows.next()? {
            items.push(read_attachment(&self.db, &library, row.get(6)?, row)?);
        }
        Ok(items)
    }

    /// Add a local PDF, preserving its original bytes and filename.
    pub fn attach(
        &mut self,
        work: ReferenceId,
        path: impl AsRef<Path>,
        role: AttachmentRole,
        mode: AttachmentMode,
    ) -> Result<Attachment> {
        self.attach_named(work, path, role, mode, "")
    }

    /// Add a PDF with a unique display label, leaving both source and
    /// managed filenames untouched. Empty rules keep the original name.
    pub fn attach_named(
        &mut self,
        work: ReferenceId,
        path: impl AsRef<Path>,
        role: AttachmentRole,
        mode: AttachmentMode,
        template: &str,
    ) -> Result<Attachment> {
        self.change(Change {
            work,
            source: path.as_ref(),
            role,
            mode,
            origin: None,
            replacing: None,
            import: None,
            template,
            cancel: &UNINTERRUPTED,
        })
    }

    /// Resolve an imported relative path only inside the selected root.
    /// A missing PDF keeps its association and can be retried or relinked.
    pub fn import_attachment(
        &mut self,
        work: ReferenceId,
        root: impl AsRef<Path>,
        relative: impl AsRef<Path>,
        role: AttachmentRole,
    ) -> Result<Attachment> {
        self.import_attachment_named(work, root, relative, role, None)
    }

    pub(super) fn import_attachment_named(
        &mut self,
        work: ReferenceId,
        root: impl AsRef<Path>,
        relative: impl AsRef<Path>,
        role: AttachmentRole,
        import: Option<&Approval<'_>>,
    ) -> Result<Attachment> {
        let (origin, path) = relative_source(root.as_ref(), relative.as_ref())?;
        self.change(Change {
            work,
            source: &path,
            role,
            mode: AttachmentMode::Managed,
            origin: Some(&origin),
            replacing: None,
            import,
            template: import.map_or("", |review| review.template),
            cancel: import.map_or(&UNINTERRUPTED, |review| review.cancel),
        })
    }

    /// Recompute the fingerprint after an intentional edit in another application.
    pub fn refresh_attachment(&mut self, id: i64) -> Result<Attachment> {
        let item = load(&self.db, id)?;
        self.refresh_if_unchanged(&item)
    }

    /// Record an intentional external edit only for the displayed association.
    pub fn refresh_if_unchanged(&mut self, original: &Attachment) -> Result<Attachment> {
        let id = original.id;
        let current = load(&self.db, id)?;
        if !self.file.matches(&self.db) || current != *original {
            return Err(Invalid);
        }
        let stamp = source_stamp(&current.path)?;
        let sha = checked_pdf(&current.path)?;
        let tx = crate::writers::foreground(&mut self.db)?;
        check_schema(&tx, false)?;
        let mut item = load(&tx, id)?;
        if item != *original || source_stamp(&item.path)? != stamp {
            return Err(Invalid);
        }
        require_active(&tx, item.work_id)?;
        tx.execute(
            "UPDATE attachments SET sha256=?1 WHERE id=?2",
            params![sha, id],
        )?;
        tx.commit()?;
        item.sha256 = Some(sha);
        Ok(item)
    }

    /// Remove exactly the confirmed association. A relink, a changed file
    /// record or a move to trash invalidates the confirmation. External files
    /// remain untouched and managed copies are cleaned up only after commit.
    pub fn remove_attachment(&mut self, original: &Attachment) -> Result<Cleanup> {
        let tx = crate::writers::foreground(&mut self.db)?;
        check_schema(&tx, false)?;
        require_active(&tx, original.work_id)?;
        if !self.file.matches(&tx) || load(&tx, original.id)? != *original {
            return Err(Invalid);
        }
        retire::queue(&tx, original.id)?;
        if tx.execute("DELETE FROM attachments WHERE id=?1", [original.id])? != 1 {
            return Err(Invalid);
        }
        if !self.file.matches(&tx) {
            return Err(Invalid);
        }
        tx.commit()?;
        Ok(self.cleanup_attachments())
    }

    /// Retry pending managed copies, keeping failed jobs for a later attempt.
    /// Use the same validation as startup recovery, one file per writer lease.
    pub fn cleanup_attachments(&mut self) -> Cleanup {
        match retire::retry(&mut self.db) {
            Ok(true) => Cleanup::Complete,
            Ok(false) | Err(_) => Cleanup::Pending,
        }
    }

    fn change(&mut self, change: Change<'_>) -> Result<Attachment> {
        let Change {
            work,
            source,
            role,
            mode,
            origin,
            replacing: review,
            import,
            template,
            cancel,
        } = change;
        local_path(source)?;
        if !self.file.matches(&self.db) {
            return Err(Invalid);
        }
        checkpoint(cancel)?;
        let tx = change.writer(&mut self.db)?;
        let prior = change.prior(&tx)?;
        if let Some(review) = import
            && review.verify_only
            && !prior
                .as_ref()
                .is_some_and(|item| !item.missing && review.confirms_copy(item))
        {
            return Err(review.changed());
        }
        let missing = local_entry(source)?.is_none();
        if let Some(review) = import
            && missing
            && review.approved.is_some()
        {
            return Err(review.changed());
        }
        if origin.is_some()
            && let Some(old) = &prior
        {
            if old.mode != AttachmentMode::Managed {
                return Err(Invalid);
            }
            if !old.missing {
                drop(tx);
                let expected = old.sha256.as_deref().ok_or(Invalid)?;
                // Only a retry of this exact source row may reuse a completed
                // copy without its source. Always rehash the managed file.
                if !missing || !import.is_some_and(|review| review.confirms_copy(old)) {
                    let hash = checked_pdf_while(source, cancel)?;
                    if let Some(review) = import
                        && review.approved != Some(hash.as_str())
                    {
                        return Err(review.changed());
                    }
                    if hash != expected {
                        return Err(StorageError::AttachmentHashMismatch);
                    }
                }
                if checked_pdf_while(&old.path, cancel)? != expected {
                    return Err(StorageError::AttachmentHashMismatch);
                }
                // A new batch needs its own proof even if no bytes moved.
                // Reacquire the writer only after hashing has finished.
                let tx = if import.is_some() {
                    crate::writers::yield_to_foreground(&self.db);
                    change.writer(&mut self.db)?
                } else {
                    self.db.transaction()?
                };
                if change.prior(&tx)? != prior {
                    return Err(Invalid);
                }
                if let Some(review) = import {
                    let receipt = CopyReceipt {
                        id: old.id,
                        sha: expected.to_owned(),
                    };
                    (review.record_copy)(&tx, receipt)?;
                    tx.commit()?;
                }
                return Ok(old.clone());
            }
            if missing {
                return Ok(old.clone());
            }
        }

        let mut staged = None;
        let (tx, path, sha) = if missing && origin.is_some() {
            (tx, None, None)
        } else {
            let stamp = source_stamp(source)?;
            reject_owned_source(&tx, &stamp.0)?;
            if mode == AttachmentMode::Managed {
                staged = Some(Staged::reserve(&tx)?);
            }
            // Neither a read snapshot nor a write lock spans the slow I/O.
            drop(tx);
            // Staged::copy hashes the actual staged bytes before publication.
            // An approved digest already implies the PDF signature was checked.
            let hash = match import {
                Some(review) => match review.approved {
                    Some(approved) => approved.to_owned(),
                    None => {
                        checked_pdf_while(source, cancel)?;
                        return Err(review.changed());
                    }
                },
                None => checked_pdf_while(source, cancel)?,
            };
            if review.is_some_and(|r| r.candidate != hash) {
                return Err(StorageError::AttachmentHashMismatch);
            }
            if origin.is_some()
                && prior
                    .as_ref()
                    .and_then(|old| old.sha256.as_ref())
                    .is_some_and(|expected| *expected != hash)
            {
                return Err(StorageError::AttachmentHashMismatch);
            }
            let path = if let Some(copy) = &mut staged {
                copy.copy(source, &hash, cancel)
                    .map_err(|error| match (import, error) {
                        (Some(review), StorageError::AttachmentHashMismatch) => review.changed(),
                        (_, error) => error,
                    })?
            } else {
                text(&std::path::absolute(source)?)?.to_owned()
            };
            checkpoint(cancel)?;
            if let Some(plan) = review {
                plan.check_previous()?;
            }
            if origin.is_some() {
                crate::writers::yield_to_foreground(&self.db);
            }
            let tx = change.writer(&mut self.db)?;
            if change.prior(&tx)? != prior || source_stamp(source)? != stamp {
                return Err(Invalid);
            }
            reject_owned_source(&tx, &stamp.0)?;
            (tx, Some(path), Some(hash))
        };
        let replacing = prior.map(|item| item.id);
        let original = file_name(source)?;
        // Name collisions and metadata edits are resolved at publication time.
        let name = if replacing.is_some() || template.is_empty() {
            original.to_owned()
        } else {
            crate::naming::available_pdf_name(&tx, work, template, original)?
        };
        checkpoint(cancel)?;
        let id = if let Some(id) = replacing {
            // Relink and retry never unlink a previous file. A present copy
            // gets its own row; a missing file could reappear after commit.
            missing::forget(&tx, id)?;
            if tx.execute(
                "UPDATE attachments SET path=?2,sha256=?3 WHERE id=?1 AND work_id=?4",
                params![id, path, sha, work.0],
            )? != 1
            {
                return Err(Invalid);
            }
            if let Some(plan) = review {
                plan.keep_previous(&tx)?;
            }
            id
        } else {
            tx.query_row(
                "INSERT INTO attachments (work_id,role,mode,name,path,sha256,origin)
                 VALUES (?1,?2,?3,?4,?5,?6,?7) RETURNING id",
                params![
                    work.0,
                    records::role_code(role),
                    records::mode_code(mode),
                    name,
                    path,
                    sha,
                    origin
                ],
                |row| row.get(0),
            )?
        };
        if origin.is_none() && replacing.is_none() && name != original {
            // Keep the source basename, never an absolute managed source path.
            tx.execute(
                "UPDATE attachments SET origin=?1 WHERE id=?2",
                params![format!(":manual:{id}:{original}"), id],
            )?;
        }
        checkpoint(cancel)?;
        // A failed readback must roll back the association before publishing
        // bytes. The staged path becomes available only on successful publish.
        let mut item = load(&tx, id)?;
        if !self.file.matches(&tx) || item.work_id != work {
            return Err(Invalid);
        }
        if let Some(copy) = staged {
            if let Some(review) = import {
                (review.record_copy)(
                    &tx,
                    CopyReceipt {
                        id,
                        sha: sha.ok_or(Invalid)?,
                    },
                )?;
            }
            copy.publish(tx)?;
            item.missing = false;
        } else {
            tx.commit()?;
        }
        Ok(item)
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
        let item = review.original();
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
