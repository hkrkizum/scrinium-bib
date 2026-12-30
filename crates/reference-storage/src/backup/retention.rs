//! Identify backup generations using the lineage of a coherent image
//! and the canonical path of the live library.
use crate::{Result, SqliteStore, StorageError::Snapshot};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;

fn read(image: &Path) -> Result<Option<String>> {
    let db = Connection::open_with_flags(image, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.pragma_update(None, "trusted_schema", false)?;
    crate::lineage::existing(&db)
}

// Derive the identity from the coherent SQLite image, not a second read
// of the live library that may have been replaced during the snapshot.
pub(super) fn for_image(location: &Path, image: &Path) -> Result<String> {
    let lineage = read(image)?.ok_or(Snapshot)?;
    let path = SqliteStore::backup_identity(location)?;
    Ok(super::hash(format!("{lineage}/{path}").as_bytes()))
}

pub(super) fn rescue_matches(
    live: &Path,
    copy: &Path,
    archive: &Path,
    expected: &str,
) -> Result<bool> {
    let actual = if read(archive)?.is_some() {
        for_image(live, copy)?
    } else {
        // Original v2 archives only recorded the canonical path. This
        // fallback is restricted to explicit recovery, never retention.
        SqliteStore::backup_identity(live)?
    };
    Ok(actual == expected)
}

impl SqliteStore {
    /// Stable location identifier for legacy recovery and source review.
    pub fn backup_identity(path: &Path) -> Result<String> {
        let canonical = std::fs::canonicalize(path)?;
        Ok(super::hash(canonical.as_os_str().as_encoded_bytes()))
    }

    /// Identify this writable library's retention group at this location.
    /// Use only after opening the library, never to grant export access.
    pub fn retention_identity(path: &Path) -> Result<String> {
        for_image(path, path)
    }
}
