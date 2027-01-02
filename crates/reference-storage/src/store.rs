//! SQLite connection handle and error contract shared by storage operations.
use rusqlite::Connection;
use std::path::Path;
use thiserror::Error;

/// Reasons why a library operation could not complete.
#[derive(Debug, Error)]
pub enum StorageError {
    /// A temporary database cannot retain a library across sessions.
    #[error("a persistent library file is required")]
    TemporaryDatabase,
    /// The file is not a supported scrinium-bib library.
    #[error("unrecognized library or unsupported schema version {0}")]
    UnsupportedSchema(i32),
    /// A library or attachment file operation failed.
    #[error("library file operation failed")]
    Backup(#[from] std::io::Error),
    /// The requested attachment cannot be read, stored or changed safely.
    #[error("invalid or unavailable attachment")]
    Attachment,
    /// Merging this record away would hide an active project membership.
    #[error("the duplicate to be removed is still in a research project")]
    ResearchMembership,
    /// A replayed PDF or the current copy differs from the recorded SHA-256.
    #[error("attachment does not match the recorded PDF hash")]
    AttachmentHashMismatch,
    /// Import confirmation stopped before committing any rows or batch metadata.
    #[error("import cancelled before publication")]
    ImportCancelled,
    /// A source PDF no longer matches the reviewed import.
    #[error("import attachment has changed")]
    ImportAttachmentChanged {
        /// Zero-based position in the displayed preview.
        row: usize,
        /// Zero-based attachment position within that row.
        slot: usize,
    },
    /// The reviewed library has moved or been replaced.
    #[error("import destination has changed")]
    ImportTargetChanged,
    /// A snapshot is incomplete, inconsistent or has an unsafe target.
    #[error("invalid library snapshot or nonempty destination")]
    Snapshot,
    /// Backup succeeded but one or more old copies need a cleanup retry.
    #[error("automatic backup cleanup is pending")]
    PendingBackupCleanup,
    /// Writing under an existing snapshot would invalidate its verified layout.
    #[error("choose a destination outside the existing backup")]
    NestedSnapshot,
    /// A stored value violates a domain invariant.
    #[error("invalid stored field: {0}")]
    InvalidField(&'static str),
    /// SQLite failed to open, read, or write the library.
    #[error("SQLite operation failed")]
    Sqlite(#[from] rusqlite::Error),
}

impl StorageError {
    pub(super) const STALE_IMPORT: &'static str = "stale import preview";

    /// Whether SQLite reported another operation holding a required lock.
    pub fn is_busy(&self) -> bool {
        use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
        matches!(self, Self::Sqlite(e) if matches!(e.sqlite_error_code(), Some(DatabaseBusy | DatabaseLocked)))
    }

    /// Whether the confirmed source or a matching decision needs a new preview.
    pub fn is_stale_import(&self) -> bool {
        matches!(
            self,
            Self::InvalidField(Self::STALE_IMPORT)
                | Self::ImportTargetChanged
                | Self::ImportAttachmentChanged { .. }
        )
    }
}

pub(super) type Result<T> = std::result::Result<T, StorageError>;

/// SQLite connection for a single library file.
pub struct SqliteStore {
    pub(super) db: Connection,
    pub(super) file: LibraryFile,
    pub(super) trash: reference_domain::TrashSession,
}

impl SqliteStore {
    pub(super) fn bind(db: Connection) -> Result<Self> {
        let file = LibraryFile::of(&db)?;
        Ok(Self {
            db,
            file,
            trash: Default::default(),
        })
    }
}

/// Physical identity of a SQLite file. A copied backup can have the same
/// canonical path, lineage and document IDs as the original library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryFile(FileId);

impl LibraryFile {
    pub(super) fn of(db: &Connection) -> Result<Self> {
        let path = db
            .path()
            .filter(|path| !path.is_empty())
            .ok_or(StorageError::TemporaryDatabase)?;
        Ok(Self::capture(Path::new(path))?)
    }

    pub(super) fn matches(&self, db: &Connection) -> bool {
        Self::of(db).as_ref().ok() == Some(self)
    }

    /// Capture without interfering with SQLite's process-wide locks.
    pub fn capture(path: &Path) -> std::io::Result<Self> {
        file_id(path).map(Self)
    }
}

#[cfg(unix)]
type FileId = (u64, u64, Option<std::time::SystemTime>);
#[cfg(windows)]
type FileId = std::sync::Arc<same_file::Handle>;

#[cfg(unix)]
fn file_id(db: &Path) -> std::io::Result<FileId> {
    use std::os::unix::fs::MetadataExt;
    // Do not open and close an extra descriptor: closing it could release
    // SQLite's process-wide POSIX record locks on this file.
    let m = db.metadata()?;
    // Inode numbers may immediately be reused after unlink. Birth time
    // remains stable on writes and renames, unlike ctime.
    Ok((m.dev(), m.ino(), m.created().ok()))
}

#[cfg(windows)]
fn file_id(db: &Path) -> std::io::Result<FileId> {
    same_file::Handle::from_path(db).map(std::sync::Arc::new)
}
