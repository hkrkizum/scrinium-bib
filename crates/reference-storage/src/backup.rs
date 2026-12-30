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
use tempfile::{Builder, TempDir};

use crate::attachments::{digest, library_path, local_entry, local_path, managed_path};
use crate::{Result, SqliteStore, StorageError::Snapshot};

mod catalog;
mod recovery;
pub(crate) mod retention;
mod review;
mod snapshot;
pub use crate::backup::review::{BackupReview, MissingPdf};
pub use crate::backup::snapshot::{BackupStats, RestoreOptions};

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

fn stage_in_parent(destination: &Path) -> Result<TempDir> {
    local_path(destination)?;
    if let Some(entry) = local_entry(destination)?
        && (!entry.is_dir() || fs::read_dir(destination)?.next().is_some())
    {
        return Err(Snapshot);
    }
    let parent = destination.parent().ok_or(Snapshot)?;
    real_directory(parent)?;
    Ok(Builder::new()
        .prefix(".scrinium-snapshot-")
        .tempdir_in(parent)?)
}

fn publish(staged: TempDir, destination: &Path) -> Result<()> {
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

// Keep derived review data out of the version-one manifest.
struct LegacyContents {
    manifest: Manifest,
    missing: Vec<MissingPdf>,
    trashed: u64,
    bytes: u64,
}

fn copy_contents(
    source_db: &Path,
    staged: &Path,
    expected: Option<&Manifest>,
) -> Result<LegacyContents> {
    let staged_db = staged.join(DATABASE);
    let hash = digest(&staged_db)?;
    if let Some(manifest) = expected
        && manifest.files.get(DATABASE) != Some(&hash)
    {
        return Err(Snapshot);
    }
    let mut db = Connection::open_with_flags(&staged_db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.pragma_update(None, "trusted_schema", false)?;
    let tx = db.transaction()?;
    crate::migration::verify_snapshot(&tx)?;
    let trashed =
        tx.query_row("SELECT count(*) FROM trash", [], |row| row.get::<_, i64>(0))? as u64;
    let mut bytes = 0u64;
    let mut manifest = Manifest {
        version: 1,
        works: tx.query_row("SELECT count(*) FROM works", [], |row| row.get::<_, i64>(0))? as u64,
        external: 0,
        managed: 0,
        unresolved: 0,
        files: BTreeMap::from([(DATABASE.to_owned(), hash)]),
    };
    let source_files = sibling(source_db, ".files");
    let target_files = sibling(&staged_db, ".files");
    fs::create_dir(&target_files)?;
    let mut missing = Vec::new();
    let digest = crate::attachments::missing::digest_column(&tx)?;
    let mut query = tx.prepare(&format!(
        "SELECT mode,path,{digest},id,work_id,name FROM attachments a ORDER BY work_id,id"
    ))?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let path: Option<String> = row.get(1)?;
        let hash: Option<String> = row.get(2)?;
        match (row.get::<_, String>(0)?.as_str(), path, hash.as_ref()) {
            ("managed", Some(name), Some(hash)) => {
                let file = managed_path(&source_files, &name)?;
                let copied = copy_checked(&file, &target_files.join(&name), hash)?;
                bytes = bytes.checked_add(copied).ok_or(Snapshot)?;
                manifest
                    .files
                    .insert(format!("{DATABASE}.files/{name}"), hash.clone());
                manifest.managed += 1;
                continue;
            }
            ("managed", None, _) => manifest.unresolved += 1,
            ("external", Some(name), Some(expected_hash)) => {
                let file = Path::new(&name);
                local_path(file)?;
                if !file.is_absolute() {
                    return Err(Snapshot);
                }
                manifest.external += 1;
                if matches!(local_entry(file), Ok(Some(meta)) if meta.is_file()) {
                    // Legacy backups retain absolute external links. Missing
                    // targets are reviewable, but a reused path must never
                    // silently attach an unrelated document on restoration.
                    if expected.is_some() {
                        real_directory(file.parent().ok_or(Snapshot)?)?;
                        if !recovery::checked_pdf(file, expected_hash)? {
                            return Err(Snapshot);
                        }
                    }
                    continue;
                }
            }
            _ => return Err(Snapshot),
        }
        missing.push(MissingPdf {
            id: row.get(3)?,
            work_id: row.get(4)?,
            name: row.get(5)?,
            sha256: hash,
        });
    }
    copy_settings(source_db, staged, &mut manifest.files)?;
    #[cfg(unix)]
    File::open(target_files)?.sync_all()?;
    Ok(LegacyContents {
        manifest,
        missing,
        trashed,
        bytes,
    })
}

fn report(folder: &Path, manifest: &Manifest, missing: u64) -> BackupReport {
    BackupReport {
        database: folder.join(DATABASE),
        works: manifest.works,
        managed: manifest.managed,
        external: manifest.external,
        missing,
    }
}

impl SqliteStore {
    /// Take a consistent snapshot into a new or empty directory. External
    /// files stay in place. A missing or modified managed file fails closed.
    pub fn backup_to(&mut self, target: impl AsRef<Path>) -> Result<BackupReport> {
        let target = std::path::absolute(target)?;
        let staged = stage_in_parent(&target)?;
        let source = library_path(&self.db)?;
        copy_database(source, &staged.path().join(DATABASE))?;
        let LegacyContents {
            manifest, missing, ..
        } = copy_contents(source, staged.path(), None)?;
        let file = File::create_new(staged.path().join(MANIFEST))?;
        serde_json::to_writer_pretty(&file, &manifest).map_err(|_| Snapshot)?;
        file.sync_all()?;
        drop(file);
        publish(staged, &target)?;
        Ok(report(&target, &manifest, missing.len() as u64))
    }

    /// Verify a snapshot and publish the restored library into a separate
    /// empty folder. Never open the backup itself as a writable database.
    pub fn restore_from(
        source: impl AsRef<Path>,
        target: impl AsRef<Path>,
    ) -> Result<BackupReport> {
        Self::restore_snapshot(source.as_ref(), target.as_ref(), &RestoreOptions::default())
    }

    fn stage_legacy(
        source: &Path,
        staged: &Path,
        expected: &Manifest,
        options: &RestoreOptions,
    ) -> Result<BackupReview> {
        let db = source.join(DATABASE);
        let database_bytes = copy_checked(
            &db,
            &staged.join(DATABASE),
            expected.files.get(DATABASE).ok_or(Snapshot)?,
        )?;
        let LegacyContents {
            manifest: actual,
            missing,
            trashed,
            bytes,
        } = copy_contents(&db, staged, Some(expected))?;
        if expected != &actual {
            return Err(Snapshot);
        }
        let stats = BackupStats {
            works: actual.works,
            trashed,
            bytes,
            managed: actual.managed,
            external: actual.external,
            missing: missing.len() as u64,
            fingerprint: snapshot::fingerprint(&actual.files)?,
            database_bytes,
            ..Default::default()
        };
        BackupReview::restore(source, options, stats, missing, Vec::new())
    }
}
