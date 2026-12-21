//! Immutable CSL originals and a single atomic index replace per batch.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use serde_json::json;
use tempfile::NamedTempFile;

use super::{Catalog, Index, Objects, StyleInfo, digest, invalid, xml};
use crate::{LOCALES, Result, validation};

const INDEX: &str = "catalog.json";
const MAX_INDEX: usize = 8 * 1024 * 1024;

/// Whether a pinned revision is a lowercase, hexadecimal SHA-256 digest.
pub fn valid_revision(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn entry(path: &Path) -> Result<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_symlink() => Err(invalid("Unexpected symbolic link in CSL path")),
        Ok(meta) => Ok(Some(meta)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

fn read(path: &Path, limit: usize) -> Result<String> {
    if !entry(path)?.is_some_and(|m| m.is_file() && m.len() <= limit as u64) {
        return Err(invalid(format!(
            "Missing or oversized CSL file: {}",
            path.display()
        )));
    }
    let mut value = String::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_string(&mut value)?;
    if value.len() > limit {
        return Err(invalid("CSL file too large"));
    }
    Ok(value)
}

pub(super) fn read_style(path: &Path) -> Result<String> {
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("csl"))
    {
        return Err(invalid("Select a local .csl file"));
    }
    read(path, validation::MAX_BYTES)
}

pub(super) fn load(root: &Path) -> Result<Index> {
    if entry(root)?.is_some_and(|m| !m.is_dir()) {
        return Err(invalid("Invalid CSL directory"));
    }
    let path = root.join(INDEX);
    if entry(&path)?.is_none() {
        return Ok(Index::default());
    }
    serde_json::from_str(&read(&path, MAX_INDEX)?).map_err(|_| invalid("Unreadable CSL catalog"))
}

fn path(root: &Path, revision: &str) -> Result<PathBuf> {
    if !valid_revision(revision) {
        return Err(invalid("Invalid CSL revision"));
    }
    Ok(root.join(format!("{revision}.csl")))
}

pub(super) fn read_object(root: &Path, item: &StyleInfo) -> Result<String> {
    let raw = read_style(&path(root, &item.revision)?)?;
    if digest(&raw) != item.revision || xml::parse(&raw, false)? != *item {
        return Err(invalid(format!("Corrupt CSL: {}", item.id)));
    }
    Ok(raw)
}

fn stage(root: &Path, bytes: &[u8]) -> Result<NamedTempFile> {
    let mut file = NamedTempFile::new_in(root)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    Ok(file)
}

pub(super) fn publish(root: &Path, base: &Index, next: &Index, objects: &Objects) -> Result<()> {
    let index = serde_json::to_vec(next).map_err(|_| invalid("Cannot encode CSL catalog"))?;
    if index.len() > MAX_INDEX {
        return Err(invalid("CSL catalog capacity exceeded"));
    }
    fs::create_dir_all(root)?;
    entry(root)?;
    let path_lock = root.join("catalog.lock");
    if entry(&path_lock)?.is_some_and(|m| !m.is_file()) {
        return Err(invalid("Invalid catalog lock"));
    }
    let lock = File::options()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path_lock)?;
    lock.try_lock()
        .map_err(|_| invalid("CSL catalog is busy"))?;
    if &load(root)? != base {
        return Err(invalid("CSL catalog changed. Reopen to review."));
    }
    // A parent may have been removed or edited outside the application
    // between preview and confirmation. Recheck all unstaged dependencies.
    for item in next
        .revisions
        .values()
        .filter_map(|versions| versions.first())
    {
        let Some(parent) = item
            .parent
            .as_ref()
            .and_then(|id| next.revisions.get(id))
            .and_then(|versions| versions.first())
        else {
            continue;
        };
        match (
            objects.contains_key(&item.revision),
            objects.contains_key(&parent.revision),
        ) {
            (true, false) => {
                read_object(root, parent)?;
            }
            (false, true) => {
                read_object(root, item)?;
            }
            _ => (),
        }
    }
    for (revision, xml) in objects {
        let target = path(root, revision)?;
        if entry(&target)?.is_none() {
            stage(root, xml.as_bytes())?
                .persist_noclobber(target)
                .map_err(|e| e.error)?;
        } else if read_style(&target)? != *xml {
            return Err(invalid("Damaged CSL revision"));
        }
    }
    // Originals are unreferenced until this last atomic write succeeds.
    stage(root, &index)?
        .persist(root.join(INDEX))
        .map_err(|e| e.error)?;
    for (id, versions) in &base.revisions {
        if next.revisions.contains_key(id) {
            continue;
        }
        for item in versions {
            // Never unlink an unrecognized object or the original import path.
            // Failure to reclaim space cannot undo an already committed index.
            if read_object(root, item).is_ok()
                && let Ok(file) = path(root, &item.revision)
                && fs::remove_file(file).is_err()
            {
                eprintln!("Could not reclaim a retired CSL revision.");
            }
        }
    }
    Ok(())
}

fn write(folder: &Path, name: &str, content: &str) -> Result<()> {
    let mut file = File::create_new(folder.join(name))?;
    file.write_all(content.as_bytes())?;
    file.sync_all()?;
    Ok(())
}

pub(super) fn export(catalog: &Catalog, id: &str, destination: &Path) -> Result<PathBuf> {
    let target = std::path::absolute(destination)?;
    if entry(&target)?.is_some() && fs::read_dir(&target)?.next().is_some() {
        return Err(invalid("Choose a new or empty export folder"));
    }
    let parent = target
        .parent()
        .ok_or_else(|| invalid("Invalid export folder"))?;
    let folder = tempfile::tempdir_in(parent)?;
    let info = catalog.required(id)?;
    let pending = Objects::new();
    write(folder.path(), "style.csl", &catalog.original(id, &pending)?)?;
    let source = info
        .parent
        .as_deref()
        .map(|p| catalog.required(p))
        .transpose()?;
    if let Some(parent) = source {
        write(
            folder.path(),
            "parent.csl",
            &catalog.original(&parent.id, &pending)?,
        )?;
    }
    let mut locales = BTreeMap::new();
    for (tag, xml) in LOCALES {
        let name = format!("locales-{tag}.xml");
        write(folder.path(), &name, xml)?;
        locales.insert(name, digest(xml));
    }
    write(
        folder.path(),
        "NOTICE.txt",
        include_str!("../../assets/NOTICE.txt"),
    )?;
    let record = json!({
        "version":1, "style":info, "parent":source,"locales":locales,
        "effectiveRevision":catalog.resolve(id)?.revision,
        "attribution":"See NOTICE.txt and the original CSL info sections for authors, contributors, sources and licenses."
    });
    let manifest = serde_json::to_string_pretty(&record)
        .map_err(|_| invalid("Cannot encode CSL provenance"))?;
    write(folder.path(), "provenance.json", &manifest)?;
    #[cfg(windows)]
    if entry(&target)?.is_some() {
        fs::remove_dir(&target)?;
    }
    fs::rename(folder.path(), &target)?;
    Ok(target.join("style.csl"))
}
