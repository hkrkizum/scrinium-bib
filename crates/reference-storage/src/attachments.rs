//! Attachment identities and paths remain independent of the input filename.

use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use self::staging::{Staged, UNINTERRUPTED, checkpoint};
use reference_domain::{CitationKey, ReferenceId};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};

use crate::StorageError::Attachment as Invalid;
use crate::{Result, SqliteStore, StorageError, check_schema};

mod audit;
pub(crate) mod missing;
mod relink;
mod retire;
pub use self::relink::RelinkReview;
use self::retire::cleanup;
pub(super) use self::retire::queue_work;
mod staging;
#[cfg(test)]
mod staging_tests;
pub use self::audit::{AttachmentAudit, AttachmentHealth, AttachmentMatch};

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
    fn code(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Supplement => "supplement",
            Self::Other => "other",
        }
    }
}

/// Whether the library owns the copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachmentMode {
    /// Copy into the library.
    Managed,
    /// Keep the original file in place.
    External,
}

impl AttachmentMode {
    fn code(self) -> &'static str {
        match self {
            Self::Managed => "managed",
            Self::External => "external",
        }
    }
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

pub(super) fn library_path(db: &Connection) -> Result<&Path> {
    db.path()
        .map(Path::new)
        .ok_or(StorageError::TemporaryDatabase)
}

pub(super) fn managed_dir(db: &Connection) -> Result<PathBuf> {
    let mut path = library_path(db)?.as_os_str().to_owned();
    path.push(".files");
    Ok(path.into())
}

fn text(path: &Path) -> Result<&str> {
    path.to_str().ok_or(Invalid)
}

fn file_name(path: &Path) -> Result<&str> {
    path.file_name().and_then(|s| s.to_str()).ok_or(Invalid)
}

// Windows junctions are not always reported as symbolic links.
fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

pub(super) fn local_entry(path: &Path) -> Result<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(meta) if is_link(&meta) => Err(Invalid),
        Ok(meta) => Ok(Some(meta)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn local_path(path: &Path) -> Result<()> {
    let value = text(path)?;
    if value.starts_with("//") || value.starts_with(r"\\") || value.contains("://") {
        return Err(Invalid);
    }
    Ok(())
}

pub(super) fn relative_source(root: &Path, relative: &Path) -> Result<(String, PathBuf)> {
    local_path(root)?;
    local_entry(root)?;
    let relative = text(relative)?.replace('\\', "/");
    let mut path = root.to_owned();
    for part in relative.split('/') {
        if part.is_empty()
            || part.contains(':')
            || part.ends_with([' ', '.'])
            || part.chars().any(char::is_control)
        {
            return Err(Invalid);
        }
        path.push(part);
        local_entry(&path)?;
    }
    Ok((relative, path))
}

fn valid_token(token: &str) -> bool {
    token
        .strip_prefix("pdf-")
        .is_some_and(|v| v.len() == 24 && v.bytes().all(|b| b.is_ascii_alphanumeric()))
}

pub(super) fn managed_path(root: &Path, name: &str) -> Result<PathBuf> {
    if !name.strip_suffix(".pdf").is_some_and(valid_token) {
        return Err(Invalid);
    }
    local_entry(root)?;
    Ok(root.join(name))
}

pub(super) fn digest(path: &Path) -> Result<String> {
    staging::digest(path, &UNINTERRUPTED)
}

pub(super) fn checked_pdf(path: &Path) -> Result<String> {
    checked_pdf_while(path, &UNINTERRUPTED)
}

fn checked_pdf_while(path: &Path, cancel: &AtomicBool) -> Result<String> {
    if !local_entry(path)?.is_some_and(|meta| meta.is_file()) {
        return Err(Invalid);
    }
    let mut header = [0; 5];
    File::open(path)?.read_exact(&mut header)?;
    if &header != b"%PDF-" {
        return Err(Invalid);
    }
    staging::digest(path, cancel)
}

fn require_active(db: &Connection, work: ReferenceId) -> Result<()> {
    if !db
        .prepare(
            "SELECT 1 FROM works WHERE id=?1 AND NOT EXISTS (SELECT 1 FROM trash WHERE work_id=?1)",
        )?
        .exists([work.0])?
    {
        return Err(Invalid);
    }
    Ok(())
}

fn staging_dir(db: &Connection) -> Result<PathBuf> {
    let mut path = managed_dir(db)?.into_os_string();
    path.push(".pending");
    Ok(path.into())
}

fn ensure_dir(path: &Path) -> Result<()> {
    if local_entry(path)?.is_none() {
        fs::create_dir(path)?;
    }
    Ok(())
}

// Detect a changed or redirected source while hashing outside the writer.
// The managed copy also undergoes byte-for-byte fingerprint verification.
fn source_stamp(path: &Path) -> Result<(PathBuf, u64, Option<std::time::SystemTime>)> {
    let meta = local_entry(path)?
        .filter(fs::Metadata::is_file)
        .ok_or(Invalid)?;
    Ok((path.canonicalize()?, meta.len(), meta.modified().ok()))
}

fn reject_owned_source(db: &Connection, canonical: &Path) -> Result<()> {
    for root in [managed_dir(db)?, staging_dir(db)?] {
        if local_entry(&root)?.is_some() && canonical.starts_with(root.canonicalize()?) {
            return Err(Invalid);
        }
    }
    Ok(())
}

fn retryable(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::PermissionDenied
            | io::ErrorKind::ReadOnlyFilesystem
            | io::ErrorKind::ResourceBusy
            | io::ErrorKind::WouldBlock
    ) || cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33))
}

// Only the unlink of a validated, unreferenced regular file can be deferred.
// Reject malformed paths, links and unexpected directories even on retry.
fn remove_unused(tx: &Transaction<'_>, filename: &str, receipt: Option<&str>) -> Result<bool> {
    let file = managed_path(&managed_dir(tx)?, filename)?;
    if tx
        .prepare("SELECT 1 FROM attachments WHERE path=?1 AND mode='managed'")?
        .exists([filename])?
    {
        return Ok(true);
    }
    let Some(meta) = local_entry(&file)? else {
        return Ok(true);
    };
    if !meta.is_file() {
        return Err(Invalid);
    }
    if let Some(expected) = receipt
        && !digest(&file).is_ok_and(|actual| actual == expected)
    {
        return Ok(false);
    }
    match fs::remove_file(file) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(e) if retryable(&e) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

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

fn load(db: &Connection, id: i64) -> Result<Attachment> {
    let digest = missing::digest_column(db)?;
    let mut query = db.prepare(&format!(
        "SELECT work_id, name, role, mode, path, {digest}, origin FROM attachments a WHERE id=?1"
    ))?;
    let mut rows = query.query([id])?;
    let row = rows.next()?.ok_or(Invalid)?;
    read_attachment(db, id, row)
}

fn read_attachment(db: &Connection, id: i64, row: &rusqlite::Row<'_>) -> Result<Attachment> {
    let role = match row.get::<_, String>(2)?.as_str() {
        "main" => AttachmentRole::Main,
        "supplement" => AttachmentRole::Supplement,
        "other" => AttachmentRole::Other,
        _ => return Err(Invalid),
    };
    let mode = match row.get::<_, String>(3)?.as_str() {
        "managed" => AttachmentMode::Managed,
        "external" => AttachmentMode::External,
        _ => return Err(Invalid),
    };
    let stored: Option<String> = row.get(4)?;
    let path = match (mode, stored) {
        (AttachmentMode::Managed, Some(name)) => managed_path(&managed_dir(db)?, &name)?,
        (AttachmentMode::Managed, None) => PathBuf::new(),
        (AttachmentMode::External, Some(name)) => {
            let path = PathBuf::from(name);
            local_path(&path)?;
            if !path.is_absolute() {
                return Err(Invalid);
            }
            path
        }
        _ => return Err(Invalid),
    };
    let missing = path.as_os_str().is_empty()
        || !matches!(local_entry(&path),Ok(Some(meta)) if meta.is_file());
    let name: String = row.get(1)?;
    let origin: Option<String> = row.get("origin")?;
    let original_name = match origin.as_deref() {
        // Imported paths cannot contain colons. The row ID distinguishes
        // multiple manual copies of the same original in the unique index.
        Some(value) if value.starts_with(":manual:") => value
            .strip_prefix(&format!(":manual:{id}:"))
            .ok_or(Invalid)?
            .to_owned(),
        // A partial restore uses a marker for an unresolved manual attachment.
        // Its original basename is still in the display name column.
        Some(value) if value.starts_with("backup-missing:") => name.clone(),
        Some(value) => value.rsplit('/').next().ok_or(Invalid)?.to_owned(),
        None => name.clone(),
    };
    Ok(Attachment {
        id,
        work_id: ReferenceId(row.get(0)?),
        name,
        original_name,
        role,
        mode,
        path,
        missing,
        sha256: row.get(5)?,
    })
}

struct Change<'a> {
    work: ReferenceId,
    source: &'a Path,
    role: AttachmentRole,
    mode: AttachmentMode,
    origin: Option<&'a str>,
    replacing: Option<&'a RelinkReview>,
    import: Option<&'a crate::transfer::PdfReview<'a>>,
    template: &'a str,
    cancel: &'a AtomicBool,
}

impl Change<'_> {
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
        let id = db
            .query_row(
                "SELECT id FROM attachments WHERE work_id=?1 AND role=?2 AND origin=?3",
                params![self.work.0, self.role.code(), origin],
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
        Self { db }.pending_attachment_cleanup()
    }

    /// Read one work from a library already opened by the application.
    /// Selection changes must not create, upgrade, or recover library files.
    pub fn preview_attachments(
        path: impl AsRef<Path>,
        work: ReferenceId,
    ) -> Result<Vec<Attachment>> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Self { db }.attachments(work)
    }

    /// Check availability across the library in citation-key order. Include
    /// external targets even when present, to preflight collection into a full archive.
    pub fn attachment_review(&self) -> Result<Vec<AttachmentReview>> {
        self.review(false)
    }

    fn review(&self, include_all: bool) -> Result<Vec<AttachmentReview>> {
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
            let file = read_attachment(&self.db, row.get(6)?, row)?;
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
        let digest = missing::digest_column(&self.db)?;
        let mut query = self.db.prepare(&format!(
            "SELECT work_id, name, role, mode, path, {digest}, id, origin
             FROM attachments a WHERE work_id=?1 ORDER BY id"
        ))?;
        let mut rows = query.query([work.0])?;
        let mut items = Vec::new();
        while let Some(row) = rows.next()? {
            items.push(read_attachment(&self.db, row.get(6)?, row)?);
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
        import: Option<&crate::transfer::PdfReview<'_>>,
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
            template: import.map_or("", |review| review.template()),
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
        if current != *original {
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
    pub fn remove_attachment(&mut self, original: &Attachment) -> Result<()> {
        let tx = crate::writers::foreground(&mut self.db)?;
        check_schema(&tx, false)?;
        require_active(&tx, original.work_id)?;
        if load(&tx, original.id)? != *original {
            return Err(Invalid);
        }
        retire::queue(&tx, original.id)?;
        if tx.execute("DELETE FROM attachments WHERE id=?1", [original.id])? != 1 {
            return Err(Invalid);
        }
        tx.commit()?;
        self.cleanup_attachments()
    }

    pub(super) fn cleanup_attachments(&mut self) -> Result<()> {
        let mut attempt = || -> Result<()> {
            let tx = crate::writers::foreground(&mut self.db)?;
            check_schema(&tx, false)?;
            cleanup(&tx)?;
            tx.commit()?;
            Ok(())
        };
        // The association change has already committed. If the cleanup
        // transaction loses the writer race its durable jobs remain queued.
        match attempt() {
            Err(e) if e.is_busy() => Ok(()),
            result => result,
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
        checkpoint(cancel)?;
        let tx = crate::writers::foreground(&mut self.db)?;
        check_schema(&tx, false)?;
        if let Some(review) = import {
            review.check_target(&tx)?;
        }
        let prior = change.prior(&tx)?;
        let missing = local_entry(source)?.is_none();
        if let Some(review) = import
            && missing
            && review.approved().is_some()
        {
            return Err(review.changed());
        }
        if origin.is_some()
            && let Some(old) = &prior
        {
            if !old.missing {
                drop(tx);
                let expected = old.sha256.as_deref().ok_or(Invalid)?;
                // Only a retry of this exact source row may reuse a completed
                // copy without its source. Always rehash the managed file.
                if !missing || !import.is_some_and(|review| review.confirms_copy(old)) {
                    let hash = checked_pdf_while(source, cancel)?;
                    if let Some(review) = import
                        && review.approved() != Some(hash.as_str())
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
                let read = self.db.transaction()?;
                if change.prior(&read)? != prior {
                    return Err(Invalid);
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
                Some(review) => match review.approved() {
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
            let tx = crate::writers::foreground(&mut self.db)?;
            check_schema(&tx, false)?;
            if let Some(review) = import {
                review.check_target(&tx)?;
            }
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
                params![work.0, role.code(), mode.code(), name, path, sha, origin],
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
        if let Some(copy) = staged {
            copy.publish(tx)?;
        } else {
            tx.commit()?;
        }
        load(&self.db, id)
    }
}
