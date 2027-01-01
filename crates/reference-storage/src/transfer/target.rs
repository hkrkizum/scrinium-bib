//! A reviewed destination binds the SQLite lineage and the actual file.
//! A copied database can have exactly the same rows and lineage.
use crate::{LibraryFile, Result};
use crate::{StorageError::ImportTargetChanged, lineage};
use rusqlite::{Connection, OpenFlags, Transaction};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) path: PathBuf,
    file: LibraryFile,
    lineage: String,
}

fn lineage(db: &Connection) -> Result<String> {
    lineage::existing(db)?.ok_or(ImportTargetChanged)
}

impl Target {
    pub(super) fn read(path: &Path) -> Result<(Self, Connection)> {
        let file = LibraryFile::capture(path).map_err(|_| ImportTargetChanged)?;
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
        if self.path != path
            || self.file != LibraryFile::capture(path).map_err(|_| ImportTargetChanged)?
        {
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

pub(super) fn read_only(path: &Path) -> Result<Connection> {
    Ok(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}
