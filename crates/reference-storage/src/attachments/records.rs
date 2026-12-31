//! Persisted attachment metadata and availability for the current database snapshot.
use super::{
    missing,
    paths::{local_entry, local_path, managed_dir, managed_path},
};
use crate::{Result, StorageError::Attachment as Invalid};
use reference_domain::{CitationKey, ReferenceId};
use rusqlite::Connection;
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
    pub(super) fn code(self) -> &'static str {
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
    pub(super) fn code(self) -> &'static str {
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

pub(crate) fn require_active(db: &Connection, work: ReferenceId) -> Result<()> {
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

pub(crate) fn load(db: &Connection, id: i64) -> Result<Attachment> {
    let digest = missing::digest_column(db)?;
    let mut query = db.prepare(&format!(
        "SELECT work_id, name, role, mode, path, {digest}, origin FROM attachments a WHERE id=?1"
    ))?;
    let mut rows = query.query([id])?;
    let row = rows.next()?.ok_or(Invalid)?;
    read_attachment(db, id, row)
}

pub(crate) fn read_attachment(
    db: &Connection,
    id: i64,
    row: &rusqlite::Row<'_>,
) -> Result<Attachment> {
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
