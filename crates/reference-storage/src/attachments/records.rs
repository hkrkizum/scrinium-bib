//! Persisted attachment metadata and availability for the current database snapshot.
use super::{
    missing,
    paths::{local_entry, local_path, managed_dir, managed_path},
};
use crate::{LibraryFile, Result, SqliteStore, StorageError::Attachment as Invalid};
use reference_domain::ReferenceId;
use reference_domain::attachment::AttachmentSource;
use rusqlite::Connection;
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Library(PathBuf, LibraryFile);

// The private source type cannot be reconstructed from public row metadata.
#[derive(Debug, PartialEq, Eq)]
struct Selected(Arc<Library>, i64, ReferenceId);

fn library(db: &Connection) -> Result<Arc<Library>> {
    Ok(Arc::new(Library(
        super::paths::library_path(db)?.to_owned(),
        LibraryFile::of(db)?,
    )))
}

impl SqliteStore {
    // One filesystem identity check per list, even for a whole-library index.
    pub(crate) fn attachment_library(&self) -> Result<Arc<Library>> {
        let library = library(&self.db)?;
        if library.1 != self.file {
            return Err(Invalid);
        }
        Ok(library)
    }
}

pub use reference_application::pdf::{Attachment, AttachmentMode, AttachmentRole};

pub(super) fn role_code(value: AttachmentRole) -> &'static str {
    match value {
        AttachmentRole::Main => "main",
        AttachmentRole::Supplement => "supplement",
        AttachmentRole::Other => "other",
    }
}

pub(super) fn mode_code(value: AttachmentMode) -> &'static str {
    match value {
        AttachmentMode::Managed => "managed",
        AttachmentMode::External => "external",
    }
}

pub use reference_domain::attachment::AttachmentReview;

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
    read_attachment(db, &library(db)?, id, row)
}

pub(crate) fn read_attachment(
    db: &Connection,
    library: &Arc<Library>,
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
    let work_id = ReferenceId(row.get(0)?);
    Ok(Attachment {
        source: AttachmentSource::new(Selected(library.clone(), id, work_id)),
        id,
        work_id,
        name,
        original_name,
        role,
        mode,
        path,
        missing,
        sha256: row.get(5)?,
    })
}
