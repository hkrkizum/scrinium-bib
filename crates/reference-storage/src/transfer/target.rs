//! A reviewed destination binds the SQLite lineage and the actual file.
//! A copied database can have exactly the same rows and lineage.
use super::{Preview, Result, read_only};
use crate::{StorageError::ImportTargetChanged, backup::retention};
use rusqlite::{Connection, Transaction};
use std::path::{Path, PathBuf};

#[cfg(unix)]
type FileId = (u64, u64);
#[cfg(windows)]
type FileId = std::sync::Arc<same_file::Handle>;

#[cfg(unix)]
fn file_id(db: &Path) -> Result<FileId> {
    use std::os::unix::fs::MetadataExt;
    // Do not open and close an extra descriptor: closing it could release
    // SQLite's process-wide POSIX record locks on this file.
    let m = db.metadata().map_err(|_| ImportTargetChanged)?;
    Ok((m.dev(), m.ino()))
}

#[cfg(windows)]
fn file_id(db: &Path) -> Result<FileId> {
    same_file::Handle::from_path(db)
        .map(std::sync::Arc::new)
        .map_err(|_| ImportTargetChanged)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) path: PathBuf,
    file: FileId,
    lineage: String,
}

fn lineage(db: &Connection) -> Result<String> {
    retention::existing(db)?.ok_or(ImportTargetChanged)
}

impl Target {
    pub(super) fn read(path: &Path) -> Result<(Self, Connection)> {
        let file = file_id(path)?;
        let mut conn = read_only(path)?;
        let tx = conn.transaction()?;
        let target = Self {
            path: path.to_owned(),
            file,
            lineage: lineage(&tx)?,
        };
        target.check_file(path)?;
        tx.commit()?;
        Ok((target, conn))
    }

    pub(super) fn check_file(&self, path: &Path) -> Result<()> {
        if self.path != path || self.file != file_id(path)? {
            return Err(ImportTargetChanged);
        }
        Ok(())
    }

    pub(super) fn check(&self, tx: &Transaction<'_>) -> Result<()> {
        self.check_file(&self.path)?;
        if lineage(tx)? != self.lineage {
            return Err(ImportTargetChanged);
        }
        Ok(())
    }
}

impl Preview {
    /// Check the destination read-only before any pre-import backup.
    /// Apply independently checks again on the actual write connection.
    pub fn check_destination(&self, path: &Path) -> Result<()> {
        self.target.check_file(path)?;
        let mut db = read_only(path)?;
        let tx = db.transaction()?;
        self.target.check(&tx)
    }
}
