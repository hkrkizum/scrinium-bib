//! Never turn an unavailable remembered path into a new empty library.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use reference_storage::{SqliteStore, StorageError};

type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "library-invalid";
const CREATE: &str = "library-create-error";
const CONFLICT: &str = "library-conflict";
const MOVE: &str = "library-relocate-error";

/// The first launch after an upgrade keeps using the original database in place.
pub(crate) fn automatic(open_last: bool, recent: &[PathBuf], legacy: &Path) -> Option<PathBuf> {
    if !open_last {
        return None;
    }
    recent
        .first()
        .cloned()
        .or_else(|| legacy.is_file().then(|| legacy.to_owned()))
}

fn absent(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(false),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(_) => Err(INVALID),
    }
}

fn destination(path: &Path) -> Result<PathBuf> {
    let path = std::path::absolute(path).map_err(|_| INVALID)?;
    let text = path.to_str().ok_or(INVALID)?;
    if text.starts_with("//")
        || text.starts_with(r"\\")
        || text.contains("://")
        || text.chars().any(char::is_control)
    {
        return Err(INVALID);
    }
    if path
        .file_name()
        .is_some_and(|f| f.eq_ignore_ascii_case("library.sqlite3"))
        && !absent(&path.with_file_name("manifest.json"))?
    {
        return Err("library-snapshot");
    }
    Ok(path)
}

/// Validate a recognized library using a read-write connection without CREATE.
pub(crate) fn existing(path: &Path) -> Result<PathBuf> {
    let path = destination(path)?;
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() && meta.len() > 0 => (),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Err("library-missing"),
        _ => return Err(INVALID),
    }
    SqliteStore::open_existing(&path).map_err(|e| {
        if e.is_busy() {
            "database-busy"
        } else {
            INVALID
        }
    })?;
    Ok(path)
}

fn ensure_free(path: &Path) -> Result<()> {
    if path.file_name().is_some_and(|f| f == "library.sqlite3")
        && !absent(&path.with_file_name("library.toml"))?
    {
        return Err(CONFLICT);
    }
    for suffix in [
        "",
        "-wal",
        "-shm",
        "-journal",
        ".files",
        ".files.pending",
        ".list-settings",
        ".editor-settings",
        ".library.toml",
    ] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        if !absent(Path::new(&name))? {
            return Err(CONFLICT);
        }
    }
    Ok(())
}

/// Build and close the DB in the target directory before publishing exclusively.
pub(crate) fn create(path: &Path) -> Result<PathBuf> {
    let path = destination(path)?;
    let parent = path.parent().ok_or(CREATE)?;
    ensure_free(&path)?;
    fs::create_dir_all(parent).map_err(|_| CREATE)?;
    let staged = tempfile::NamedTempFile::new_in(parent).map_err(|_| CREATE)?;
    drop(SqliteStore::open(staged.path()).map_err(|_| CREATE)?);
    staged.as_file().sync_all().map_err(|_| CREATE)?;
    ensure_free(&path)?;
    staged.persist_noclobber(&path).map_err(|err| {
        if err.error.kind() == io::ErrorKind::AlreadyExists {
            CONFLICT
        } else {
            CREATE
        }
    })?;
    Ok(path)
}

/// Only an explicit positional CLI argument retains the old open-or-create behavior.
pub(crate) fn explicit(path: &Path) -> Result<PathBuf> {
    if absent(path)? {
        create(path)
    } else {
        existing(path)
    }
}

/// The verified destination and counts displayed by the switch dialog.
pub(crate) struct Relocation {
    pub database: PathBuf,
    pub works: u64,
    pub managed: u64,
    pub external: u64,
    pub missing: u64,
}

/// Preserve the original library. Restore verifies the manifest and publishes
/// only the checked copy, including portable settings and managed PDFs.
pub(crate) fn relocate(db: &Path, folder: &Path) -> Result<Relocation> {
    let folder = std::path::absolute(folder).map_err(|_| MOVE)?;
    let parent = folder.parent().ok_or(MOVE)?;
    if !absent(&folder)? && fs::read_dir(&folder).map_err(|_| MOVE)?.next().is_some() {
        return Err(MOVE);
    }
    let mut source = SqliteStore::open_existing(db).map_err(|_| INVALID)?;
    let stage = tempfile::tempdir_in(parent).map_err(|_| MOVE)?;
    let snapshot = stage.path().join("snapshot");
    source.backup_to(&snapshot).map_err(|_| MOVE)?;
    let copy = SqliteStore::restore_from(&snapshot, folder).map_err(|_| MOVE)?;
    Ok(Relocation {
        database: copy.database,
        works: copy.works,
        managed: copy.managed,
        external: copy.external,
        missing: copy.missing,
    })
}
pub(crate) fn check_index(db: &Path) -> std::result::Result<bool, StorageError> {
    SqliteStore::open_existing(db)?.verify_search_index()
}
