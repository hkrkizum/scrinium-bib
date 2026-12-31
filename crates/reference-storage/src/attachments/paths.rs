//! Resolve local attachment sources, private staging paths and managed tokens.
use crate::{Result, StorageError, StorageError::Attachment as Invalid};
use rusqlite::Connection;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub(crate) fn library_path(db: &Connection) -> Result<&Path> {
    db.path()
        .map(Path::new)
        .ok_or(StorageError::TemporaryDatabase)
}

pub(super) fn managed_dir(db: &Connection) -> Result<PathBuf> {
    let mut path = library_path(db)?.as_os_str().to_owned();
    path.push(".files");
    Ok(path.into())
}

pub(super) fn text(path: &Path) -> Result<&str> {
    path.to_str().ok_or(Invalid)
}

pub(super) fn file_name(path: &Path) -> Result<&str> {
    path.file_name().and_then(|s| s.to_str()).ok_or(Invalid)
}

// Windows junctions are not always reported as symbolic links.
pub(super) fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

pub(crate) fn local_entry(path: &Path) -> Result<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(meta) if is_link(&meta) => Err(Invalid),
        Ok(meta) => Ok(Some(meta)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn local_path(path: &Path) -> Result<()> {
    let value = text(path)?;
    if value.starts_with("//") || value.starts_with(r"\\") || value.contains("://") {
        return Err(Invalid);
    }
    Ok(())
}

pub(crate) fn relative_source(root: &Path, relative: &Path) -> Result<(String, PathBuf)> {
    local_path(root)?;
    local_entry(root)?;
    let relative = text(relative)?.replace('\\', "/");
    let mut path = root.to_owned();
    for part in relative.split('/') {
        if part.is_empty()
            || part.contains(':')
            || part.ends_with([' ', '.'])
            || part.chars().any(char::is_control)
        {
            return Err(Invalid);
        }
        path.push(part);
        local_entry(&path)?;
    }
    Ok((relative, path))
}

pub(super) fn valid_token(token: &str) -> bool {
    token
        .strip_prefix("pdf-")
        .is_some_and(|v| v.len() == 24 && v.bytes().all(|b| b.is_ascii_alphanumeric()))
}

pub(crate) fn managed_path(root: &Path, name: &str) -> Result<PathBuf> {
    if !name.strip_suffix(".pdf").is_some_and(valid_token) {
        return Err(Invalid);
    }
    local_entry(root)?;
    Ok(root.join(name))
}

pub(super) fn staging_dir(db: &Connection) -> Result<PathBuf> {
    let mut path = managed_dir(db)?.into_os_string();
    path.push(".pending");
    Ok(path.into())
}

pub(super) fn ensure_dir(path: &Path) -> Result<()> {
    if local_entry(path)?.is_none() {
        fs::create_dir(path)?;
    }
    Ok(())
}

// Detect a changed or redirected source while hashing outside the writer.
// The managed copy also undergoes byte-for-byte fingerprint verification.
pub(crate) fn source_stamp(path: &Path) -> Result<(PathBuf, u64, Option<std::time::SystemTime>)> {
    let meta = local_entry(path)?
        .filter(fs::Metadata::is_file)
        .ok_or(Invalid)?;
    Ok((path.canonicalize()?, meta.len(), meta.modified().ok()))
}

pub(super) fn reject_owned_source(db: &Connection, canonical: &Path) -> Result<()> {
    for root in [managed_dir(db)?, staging_dir(db)?] {
        if local_entry(&root)?.is_some() && canonical.starts_with(root.canonicalize()?) {
            return Err(Invalid);
        }
    }
    Ok(())
}
