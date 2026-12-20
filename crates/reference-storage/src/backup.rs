//! Verified, portable library snapshots. Only fixed filenames and validated
//! managed tokens are ever resolved; the manifest supplies no path to open.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::{self, File},
    path::{Path, PathBuf},
};

use rusqlite::{Connection, MAIN_DB, OpenFlags, TransactionBehavior, backup::NO_PROGRESS};
use serde::{Deserialize, Serialize};
use tempfile::{Builder, TempDir};

use crate::attachments::{digest, library_path, local_entry, local_path, managed_path};
use crate::{Result, SqliteStore, StorageError::Snapshot, check_schema};

const DATABASE: &str = "library.sqlite3";
const MANIFEST: &str = "manifest.json";
const SETTINGS: [&str; 2] = [".editor-settings", ".list-settings"];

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

fn copy_checked(source: &Path, destination: &Path, expected: &str) -> Result<()> {
    require_file(source)?;
    // Use a newly created file rather than inheriting source permissions.
    let mut out = File::create_new(destination)?;
    std::io::copy(&mut File::open(source)?, &mut out)?;
    out.sync_all()?;
    if digest(destination)? != expected {
        return Err(Snapshot);
    }
    Ok(())
}

fn stage_in_parent(destination: &Path) -> Result<TempDir> {
    local_path(destination)?;
    if let Some(entry) = local_entry(destination)?
        && (!entry.is_dir() || fs::read_dir(destination)?.next().is_some())
    {
        return Err(Snapshot);
    }
    let parent = destination.parent().ok_or(Snapshot)?;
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

fn copy_contents(
    source_db: &Path,
    staged: &Path,
    expected: Option<&Manifest>,
) -> Result<(Manifest, u64)> {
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
    let mut unavailable = 0;
    let mut query = tx.prepare("SELECT mode,path,sha256 FROM attachments")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let path: Option<String> = row.get(1)?;
        let hash: Option<String> = row.get(2)?;
        match (row.get::<_, String>(0)?.as_str(), path, hash) {
            ("managed", Some(name), Some(hash)) => {
                let file = managed_path(&source_files, &name)?;
                copy_checked(&file, &target_files.join(&name), &hash)?;
                manifest
                    .files
                    .insert(format!("{DATABASE}.files/{name}"), hash);
                manifest.managed += 1;
            }
            ("managed", None, None) => manifest.unresolved += 1,
            ("external", Some(name), _) => {
                let file = Path::new(&name);
                local_path(file)?;
                if !file.is_absolute() {
                    return Err(Snapshot);
                }
                manifest.external += 1;
                if !matches!(local_entry(file), Ok(Some(meta)) if meta.is_file()) {
                    unavailable += 1;
                }
            }
            _ => return Err(Snapshot),
        }
    }
    for suffix in SETTINGS {
        let source = sibling(source_db, suffix);
        if local_entry(&source)?.is_some() {
            require_file(&source)?;
            let hash = digest(&source)?;
            copy_checked(&source, &sibling(&staged_db, suffix), &hash)?;
            manifest.files.insert(format!("{DATABASE}{suffix}"), hash);
        }
    }
    #[cfg(unix)]
    File::open(target_files)?.sync_all()?;
    Ok((manifest, unavailable))
}

fn report(folder: &Path, manifest: &Manifest, unavailable: u64) -> BackupReport {
    BackupReport {
        database: folder.join(DATABASE),
        works: manifest.works,
        managed: manifest.managed,
        external: manifest.external,
        missing: manifest.unresolved + unavailable,
    }
}

impl SqliteStore {
    /// Take a consistent snapshot into a new or empty directory. External
    /// files stay in place. A missing or modified managed file fails closed.
    pub fn backup_to(&mut self, target: impl AsRef<Path>) -> Result<BackupReport> {
        let target = std::path::absolute(target)?;
        let staged = stage_in_parent(&target)?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_schema(&tx, false)?;
        // Hold the write reservation until all managed files are verified.
        // A separate reader includes committed WAL frames in the backup.
        let source = library_path(&tx)?;
        let reader = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let dest = staged.path().join(DATABASE);
        reader.backup(MAIN_DB, &dest, NO_PROGRESS)?;
        File::options().write(true).open(&dest)?.sync_all()?;
        let (manifest, unavailable) = copy_contents(source, staged.path(), None)?;
        let file = File::create_new(staged.path().join(MANIFEST))?;
        serde_json::to_writer_pretty(&file, &manifest).map_err(|_| Snapshot)?;
        file.sync_all()?;
        drop(file);
        tx.commit()?;
        publish(staged, &target)?;
        Ok(report(&target, &manifest, unavailable))
    }

    /// Verify a snapshot and publish the restored library into a separate
    /// empty folder. Never open the backup itself as a writable database.
    pub fn restore_from(
        source: impl AsRef<Path>,
        target: impl AsRef<Path>,
    ) -> Result<BackupReport> {
        let source = source.as_ref();
        local_path(source)?;
        if !local_entry(source)?.is_some_and(|meta| meta.is_dir()) {
            return Err(Snapshot);
        }
        let target = std::path::absolute(target)?;
        let staged = stage_in_parent(&target)?;
        let file = source.join(MANIFEST);
        require_file(&file)?;
        let expected: Manifest =
            serde_json::from_reader(File::open(file)?).map_err(|_| Snapshot)?;
        let db = source.join(DATABASE);
        copy_checked(
            &db,
            &staged.path().join(DATABASE),
            expected.files.get(DATABASE).ok_or(Snapshot)?,
        )?;
        let (actual, unavailable) = copy_contents(&db, staged.path(), Some(&expected))?;
        if expected != actual {
            return Err(Snapshot);
        }
        publish(staged, &target)?;
        Ok(report(&target, &actual, unavailable))
    }
}
