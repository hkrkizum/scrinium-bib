//! The shared destination registry and atomic file protocol. This layer
//! cannot publish a project or authorize a tracked refresh on its own.
use crate::{config, policy::Origin};
use reference_citation::quarto::Format;
use reference_domain::Reference;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

// Only the local application profile can authorize writes. Never accept paths
// from imported preferences or a restored library.toml.
pub type Outcome<T> = Result<T, &'static str>;
pub(super) const LOCAL: &str = "sync-settings";
pub(super) const SOURCE: &str = "sync-source";
pub(super) const WRITE: &str = "quarto-write";
pub(super) const EXTERNAL: &str = "sync-external";
pub(super) const LIBRARY: &str = "sync-library";
pub(super) const LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub enum Source {
    Fixed(Vec<i64>),
    Paper(String),
    Live(Origin),
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    #[serde(default)]
    pub(super) instance: String,
    pub path: PathBuf,
    pub source: Source,
    pub format: Format,
    pub(super) digest: String,
    pub(super) keys: Vec<String>,
    #[serde(default)]
    pub(super) owners: Owners,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) waiting: Option<Revision>,
}

impl Link {
    pub fn pending(&self) -> bool {
        self.waiting.is_some()
    }

    pub fn count(&self) -> usize {
        self.keys.len()
    }
}

// Both sides of a single interrupted replacement, scoped to a link already
// bound to this database and destination. Never grants write permission.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Revision {
    pub(super) digest: String,
    pub(super) keys: Vec<String>,
    #[serde(default)]
    pub(super) owners: Owners,
}

/// Short titles are for review only. Within the verified library the immutable
/// row ID, not a matching output key or title, establishes identity.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Owner {
    pub id: i64,
    pub title: String,
}

// Remember even the keys removed from a live selection. Adding a new record
// later must not silently repurpose a key still cited in a manuscript.
// None records a previously published key from a legacy, key-only registry.
pub(super) type Owners = BTreeMap<String, Option<Owner>>;

pub(super) fn keys(works: &[Reference]) -> Vec<String> {
    works
        .iter()
        .map(|work| work.citation_key.publication().to_owned())
        .collect()
}

pub(super) fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(super) fn unchanged(path: &Path, expected: &str) -> Outcome<()> {
    if file_digest(path)? == expected {
        Ok(())
    } else {
        Err(EXTERNAL)
    }
}

#[cfg(test)]
thread_local! {
    static CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn checks() -> usize {
    CHECKS.with(std::cell::Cell::get)
}

// An offline destination is not evidence of a failed write.
pub(super) fn file_digest(path: &Path) -> Outcome<String> {
    #[cfg(test)]
    CHECKS.with(|n| n.set(n.get() + 1));
    let meta = path.symlink_metadata().map_err(|_| EXTERNAL)?;
    if !meta.is_file() || path.canonicalize().map_err(|_| EXTERNAL)? != path {
        return Err(EXTERNAL);
    }
    let mut hash = Sha256::new();
    let mut file = fs::File::open(path).map_err(|_| EXTERNAL)?;
    let mut buffer = [0; 16384];
    loop {
        let n = file.read(&mut buffer).map_err(|_| EXTERNAL)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    let current: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok(current)
}

// Do not truncate the target. Verify the old contents again immediately
// before switching the directory entry. Abandoned stages clean themselves up.
pub(super) fn replace(
    path: &Path,
    expected: &str,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> Outcome<()> {
    unchanged(path, expected)?;
    if path
        .metadata()
        .map_err(|_| EXTERNAL)?
        .permissions()
        .readonly()
    {
        return Err(WRITE);
    }
    let mut stage =
        tempfile::NamedTempFile::new_in(path.parent().ok_or(WRITE)?).map_err(|_| WRITE)?;
    write(stage.as_file_mut()).map_err(|_| WRITE)?;
    stage.as_file().sync_all().map_err(|_| WRITE)?;
    unchanged(path, expected)?;
    stage.persist(path).map_err(|_| WRITE)?;
    Ok(())
}

#[derive(Clone)]
pub struct Registry {
    pub(super) db: PathBuf,
    pub(super) file: PathBuf,
    pub(super) projects: PathBuf,
}

pub(super) fn compatible(path: &Path, format: Format) -> bool {
    path.is_absolute()
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(format.extension()))
}

impl Registry {
    pub fn local(db: &Path) -> Outcome<Self> {
        Self::at(&config::config_dir(), db)
    }

    #[cfg(test)]
    pub(crate) fn isolated(root: &Path, db: &Path) -> Outcome<Self> {
        Self::at(root, db)
    }

    pub(super) fn at(root: &Path, db: &Path) -> Outcome<Self> {
        let db = db.canonicalize().map_err(|_| LOCAL)?;
        let id = digest(db.as_os_str().as_encoded_bytes());
        Ok(Self {
            db,
            file: root.join("exports").join(format!("{id}.json")),
            projects: root.join("projects").join(id),
        })
    }

    pub fn list(&self) -> Outcome<Vec<Link>> {
        if !self
            .file
            .with_extension("pending")
            .try_exists()
            .map_err(|_| LOCAL)?
        {
            let links = Self::read(&self.file)?;
            if links.iter().all(|link| link.waiting.is_none()) {
                return Ok(links);
            }
        }
        let _lock = self.lock()?;
        self.recover()
    }

    // Under the registry lock, resolve a crash between replacing the output and
    // publishing its new digest. Never replay a write to the user's document.
    pub(super) fn recover(&self) -> Outcome<Vec<Link>> {
        let mut previous = Self::read(&self.file)?;
        let staged = self.file.with_extension("pending");
        let interrupted = staged.try_exists().map_err(|_| LOCAL)?;
        if interrupted {
            let next = Self::read(&staged)?;
            if next.len() != previous.len() {
                return Err(LOCAL);
            }
            let mut changes = previous
                .iter_mut()
                .zip(next)
                .filter(|(old, new)| **old != *new);
            let (old, new) = changes.next().ok_or(LOCAL)?;
            if changes.next().is_some()
                || old.instance != new.instance
                || old.source != new.source
                || old.path != new.path
                || old.format != new.format
                || old.digest == new.digest
                || new.waiting.is_some()
            {
                return Err(LOCAL);
            }
            let revision = Revision {
                digest: new.digest,
                keys: new.keys,
                owners: new.owners,
            };
            if old.waiting.as_ref().is_some_and(|held| held != &revision) {
                return Err(LOCAL);
            }
            old.waiting = Some(revision);
            // Commit the recovery evidence first. A crash before unlinking
            // leaves the same revision on both sides and is idempotent.
            self.persist(&previous, &self.file)?;
            fs::remove_file(staged).map_err(|_| LOCAL)?;
        }
        let mut changed = false;
        for link in &mut previous {
            if link.waiting.is_some()
                && let Ok(actual) = file_digest(&link.path)
                && let Some(revision) = link.waiting.take()
            {
                if actual == revision.digest {
                    link.digest = revision.digest;
                    link.keys = revision.keys;
                    link.owners = revision.owners;
                }
                // Old and third-party bytes keep the old seal. The latter
                // will fail unchanged(), even on an automatic update.
                changed = true;
            }
        }
        if changed {
            self.persist(&previous, &self.file)?;
        }
        Ok(previous)
    }

    pub(super) fn read(file: &Path) -> Outcome<Vec<Link>> {
        let Some(json) = config::legacy_text(file, LIMIT).map_err(|_| LOCAL)? else {
            return Ok(Vec::new());
        };
        let links: Vec<Link> = serde_json::from_str(&json).map_err(|_| LOCAL)?;
        for link in &links {
            if !compatible(&link.path, link.format) {
                return Err(LOCAL);
            }
        }
        Ok(links)
    }

    pub(super) fn lock(&self) -> Outcome<fs::File> {
        let parent = self.file.parent().ok_or(LOCAL)?;
        fs::create_dir_all(parent).map_err(|_| LOCAL)?;
        let lock = fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.file.with_extension("lock"))
            .map_err(|_| LOCAL)?;
        lock.try_lock().map_err(|_| LOCAL)?;
        Ok(lock)
    }

    pub(super) fn edit<T>(&self, change: impl FnOnce(&mut Vec<Link>) -> Outcome<T>) -> Outcome<T> {
        let _lock = self.lock()?;
        let mut links = self.recover()?;
        let result = change(&mut links)?;
        self.persist(&links, &self.file)?;
        Ok(result)
    }

    pub(super) fn persist(&self, links: &[Link], path: &Path) -> Outcome<()> {
        let parent = self.file.parent().ok_or(LOCAL)?;
        let data = serde_json::to_vec(&links).map_err(|_| LOCAL)?;
        if data.len() as u64 > LIMIT {
            return Err(LOCAL);
        }
        let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| LOCAL)?;
        temp.write_all(&data).map_err(|_| LOCAL)?;
        temp.as_file().sync_all().map_err(|_| LOCAL)?;
        temp.persist(path).map_err(|_| LOCAL)?;
        Ok(())
    }
}
