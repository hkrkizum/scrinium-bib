//! Verified, portable library snapshots. Only fixed filenames and validated
//! managed tokens are ever resolved; the manifest supplies no path to open.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::{self, File},
    path::{Path, PathBuf},
};

use rusqlite::{Connection, MAIN_DB, OpenFlags, backup::NO_PROGRESS};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use tempfile::{Builder, TempDir};

use crate::attachments::{digest, local_entry, local_path};
use crate::{
    Result, SqliteStore,
    StorageError::{NestedSnapshot, Snapshot},
};

mod catalog;
mod legacy;
mod recovery;
mod retention;
mod review;
mod snapshot;
pub use crate::backup::review::{BackupReview, MissingPdf};

/// Counts include works in the trash. Byte sizes exclude directory overhead.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupStats {
    /// Total references.
    pub works: u64,
    /// Subset currently in the trash.
    pub trashed: u64,
    /// Library-owned PDF associations.
    pub managed: u64,
    /// External PDF associations.
    pub external: u64,
    /// Unavailable PDFs, including unresolved imports.
    pub missing: u64,
    /// Bytes in available PDFs.
    pub bytes: u64,
    /// Bytes in the SQLite image.
    pub database_bytes: u64,
    /// The snapshot intentionally omits all PDFs.
    pub automatic: bool,
    /// A manual snapshot explicitly omitted one or more unavailable PDFs.
    pub partial: bool,
    /// Creation time in UTC seconds since the Unix epoch.
    pub created: i64,
    /// Hash of lineage and location, or of location alone for old snapshots.
    pub library_id: String,
    /// Hash of the SQLite image and per-library settings.
    pub fingerprint: String,
    /// Recorded PDF digests, or verified captured digests for manual backups.
    pub pdf_hashes: Vec<String>,
    /// Bytes for each digest in PDF order, zero when unavailable.
    pub pdf_sizes: Vec<u64>,
}

/// Recovery sources and explicit exceptions to complete managed recovery.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RestoreOptions {
    /// Live library database whose PDF files may be used.
    pub library: Option<PathBuf>,
    /// Another full backup containing matching PDFs.
    pub rescue: Option<PathBuf>,
    /// Keep verified original external links instead of making managed copies.
    pub relink: bool,
    /// Retain unresolved attachments when their bytes cannot be recovered.
    pub allow_partial: bool,
}

const DATABASE: &str = "library.sqlite3";
const MANIFEST: &str = "manifest.json";
fn settings(database: &Path) -> [(&'static str, PathBuf); 3] {
    let library = if database.file_name().is_some_and(|n| n == DATABASE) {
        database.with_file_name("library.toml")
    } else {
        sibling(database, ".library.toml")
    };
    [
        (
            "library.sqlite3.editor-settings",
            sibling(database, ".editor-settings"),
        ),
        (
            "library.sqlite3.list-settings",
            sibling(database, ".list-settings"),
        ),
        ("library.toml", library),
    ]
}

fn copy_settings(
    database: &Path,
    staged: &Path,
    files: &mut BTreeMap<String, String>,
) -> Result<()> {
    for (name, source) in settings(database) {
        if local_entry(&source)?.is_some() {
            require_file(&source)?;
            let hash = digest(&source)?;
            copy_checked(&source, &staged.join(name), &hash)?;
            files.insert(name.into(), hash);
        }
    }
    Ok(())
}

// SQLite's online backup reads a coherent image, including committed WAL
// pages. Release it before copying PDFs or inspecting external locations.
fn copy_database(source: &Path, dest: &Path) -> Result<()> {
    let reader = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    reader.backup(MAIN_DB, dest, NO_PROGRESS)?;
    drop(reader);
    // Keep a standalone image, even when the source uses WAL.
    let db = Connection::open_with_flags(dest, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let mode: String = db.query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0))?;
    if mode != "delete" {
        return Err(Snapshot);
    }
    crate::exports::detach_snapshot(&db)?;
    drop(db);
    File::options().write(true).open(dest)?.sync_all()?;
    Ok(())
}

/// Completed snapshot or restored library, including records in the trash.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupReport {
    /// Open this file to use the restored library.
    pub database: PathBuf,
    /// Number of works including trashed works.
    pub works: u64,
    /// Verified managed PDF copies.
    pub managed: u64,
    /// Links preserved without copying their targets.
    pub external: u64,
    /// Unresolved imports and currently unavailable external links.
    pub missing: u64,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    works: u64,
    managed: u64,
    external: u64,
    unresolved: u64,
    files: BTreeMap<String, String>,
}

fn sibling(database: &Path, suffix: &str) -> PathBuf {
    let mut path = OsString::from(database);
    path.push(suffix);
    path.into()
}

fn require_file(path: &Path) -> Result<()> {
    if !local_entry(path)?.is_some_and(|meta| meta.is_file()) {
        return Err(Snapshot);
    }
    Ok(())
}

fn real_directory(path: &Path) -> Result<()> {
    local_path(path)?;
    for ancestor in std::path::absolute(path)?.ancestors() {
        if !local_entry(ancestor)?.is_some_and(|m| m.is_dir()) {
            return Err(Snapshot);
        }
    }
    Ok(())
}

fn copy_checked(source: &Path, destination: &Path, expected: &str) -> Result<u64> {
    require_file(source)?;
    // Use a newly created file rather than inheriting source permissions.
    let mut out = File::create_new(destination)?;
    let bytes = std::io::copy(&mut File::open(source)?, &mut out)?;
    out.sync_all()?;
    if digest(destination)? != expected {
        return Err(Snapshot);
    }
    Ok(bytes)
}

impl SqliteStore {
    /// Check the existing directory before creating *any* backup or restore
    /// output in it, including a per-library automatic backup subdirectory.
    pub fn check_backup_parent(parent: &Path) -> Result<()> {
        if !parent.is_absolute() {
            return Err(Snapshot);
        }
        real_directory(parent)?;
        // Check fixed names only. An unreadable or damaged archive needs the
        // same protection as a healthy one, including during offline recovery.
        for dir in parent.canonicalize()?.ancestors() {
            if local_entry(&dir.join(MANIFEST))?.is_some()
                && local_entry(&dir.join(DATABASE))?.is_some()
            {
                return Err(NestedSnapshot);
            }
        }
        Ok(())
    }
}

fn stage_in_parent(destination: &Path) -> Result<TempDir> {
    local_path(destination)?;
    if let Some(entry) = local_entry(destination)?
        && (!entry.is_dir() || fs::read_dir(destination)?.next().is_some())
    {
        return Err(Snapshot);
    }
    let parent = destination.parent().ok_or(Snapshot)?;
    SqliteStore::check_backup_parent(parent)?;
    Ok(Builder::new()
        .prefix(".scrinium-snapshot-")
        .tempdir_in(parent)?)
}

fn publish(staged: TempDir, destination: &Path) -> Result<()> {
    SqliteStore::check_backup_parent(destination.parent().ok_or(Snapshot)?)?;
    // Unix can atomically replace an empty directory. Windows requires that
    // it be absent; remove_dir itself rejects nonempty destinations.
    #[cfg(windows)]
    if local_entry(destination)?.is_some() {
        fs::remove_dir(destination)?;
    }
    #[cfg(unix)]
    File::open(staged.path())?.sync_all()?;
    fs::rename(staged.path(), destination)?;
    #[cfg(unix)]
    File::open(destination.parent().ok_or(Snapshot)?)?.sync_all()?;
    Ok(())
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn fingerprint(files: &BTreeMap<String, String>) -> Result<String> {
    let mut components = vec![files.get(DATABASE).ok_or(Snapshot)?.clone()];
    for (name, _) in settings(Path::new(DATABASE)) {
        components.push(files.get(name).cloned().unwrap_or_default());
    }
    Ok(hash(components.join("/").as_bytes()))
}

fn checked_pdf(path: &Path, sha: &str) -> Result<bool> {
    require_file(path)?;
    let mut header = [0; 5];
    File::open(path)?.read_exact(&mut header)?;
    Ok(&header == b"%PDF-" && digest(path)? == sha)
}
