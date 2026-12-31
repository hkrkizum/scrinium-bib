//! Explicit output links, with external edit detection and scoped consent.
pub(crate) mod projects;
use super::batch;
use crate::{config, policy::Origin};
use reference_citation::quarto::{self, Format};
use reference_domain::{Reference, ReferenceId};
use reference_storage::SqliteStore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
#[cfg(test)]
mod tests;

// Only the local application profile can authorize writes. Never accept paths
// from imported preferences or a restored library.toml.
pub(crate) type Outcome<T> = Result<T, &'static str>;
const LOCAL: &str = "sync-settings";
const SOURCE: &str = "sync-source";
const WRITE: &str = "quarto-write";
const EXTERNAL: &str = "sync-external";
const LIBRARY: &str = "sync-library";
const LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum Source {
    Fixed(Vec<i64>),
    Paper(String),
    Live(Origin),
}

impl Source {
    fn records(&self, db: &Path) -> Outcome<Vec<Reference>> {
        let mut expected = BTreeMap::new();
        let mut ids = match self {
            Self::Fixed(ids) => ids.iter().copied().map(ReferenceId).collect(),
            Self::Live(origin) => batch::live_ids(db, origin).map_err(|_| SOURCE)?,
            Self::Paper(id) => {
                let cfg = config::library(db).map_err(|_| SOURCE)?;
                let paper = cfg
                    .papers
                    .into_values()
                    .find(|p| p.identity.as_ref() == Some(id))
                    .ok_or(SOURCE)?;
                paper
                    .entries
                    .into_iter()
                    .map(|entry| {
                        let id = ReferenceId(entry.id);
                        expected.insert(id, entry.key);
                        id
                    })
                    .collect()
            }
        };
        let mut seen = std::collections::HashSet::new();
        ids.retain(|id| seen.insert(*id));
        if !(1..=1000).contains(&ids.len()) {
            return Err(SOURCE);
        }
        let works = SqliteStore::read_selection(db, &ids).map_err(|_| SOURCE)?;
        // Automatic refresh must not reassign a saved citation. For an older
        // paper accept only its exact local key until the user saves again.
        for work in &works {
            if let Some(key) = expected.get(&work.id)
                && key != work.citation_key.publication()
                && (reference_domain::citation_token(key).is_some()
                    || key != work.citation_key.as_str())
            {
                return Err(SOURCE);
            }
        }
        Ok(works)
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Link {
    #[serde(default)]
    instance: String,
    pub(crate) path: PathBuf,
    pub(crate) source: Source,
    pub(crate) format: Format,
    digest: String,
    keys: Vec<String>,
    #[serde(default)]
    owners: Owners,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    waiting: Option<Revision>,
}

impl Link {
    pub(crate) fn pending(&self) -> bool {
        self.waiting.is_some()
    }

    pub(crate) fn count(&self) -> usize {
        self.keys.len()
    }
}

// Both sides of a single interrupted replacement, scoped to a link already
// bound to this database and destination. Never grants write permission.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Revision {
    digest: String,
    keys: Vec<String>,
    #[serde(default)]
    owners: Owners,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Updated,
    Same,
    Review {
        digest: String,
        removed: Vec<String>,
        changed: Vec<Reassignment>,
    },
}

/// Short titles are for review only. Within the verified library the immutable
/// row ID, not a matching output key or title, establishes identity.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Owner {
    pub(crate) id: i64,
    pub(crate) title: String,
}

impl Owner {
    fn from_work(work: &Reference) -> Self {
        let mut chars = work.bibliography.title.chars().filter(|c| !c.is_control());
        let mut title: String = chars.by_ref().take(120).collect();
        if chars.next().is_some() {
            title.push_str("...");
        }
        Self {
            id: work.id.0,
            title,
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Reassignment {
    pub(crate) key: String,
    pub(crate) previous: Option<Owner>,
    pub(crate) next: Owner,
}

// Remember even the keys removed from a live selection. Adding a new record
// later must not silently repurpose a key still cited in a manuscript.
// None records a previously published key from a legacy, key-only registry.
type Owners = BTreeMap<String, Option<Owner>>;

impl Link {
    fn owner(&self, key: &str) -> Option<&Owner> {
        self.owners.get(key)?.as_ref()
    }

    fn review(&self, keys: &[String], works: &[Reference]) -> (Owners, Vec<Reassignment>) {
        let mut owners = self.owners.clone();
        for key in &self.keys {
            owners.entry(key.clone()).or_default();
        }
        let mut changed = Vec::new();
        for (key, work) in keys.iter().zip(works) {
            let next = Owner::from_work(work);
            if let Some(previous) = owners.insert(key.clone(), Some(next.clone()))
                && previous.as_ref().is_none_or(|old| old.id != next.id)
            {
                changed.push(Reassignment {
                    key: key.clone(),
                    previous,
                    next,
                });
            }
        }
        (owners, changed)
    }
}

/// Run on the database worker. Only publication data reaches the store.
pub(crate) fn publish(request: &crate::contracts::PublishRequest) -> Outcome<projects::Published> {
    match request.locator.as_deref() {
        Some(page) => {
            projects::publish_with(&request.db, &request.target, &request.ids, Some(page))
        }
        None => projects::publish(&request.db, &request.target, &request.ids),
    }
}

/// Count published occurrences using only the device's committed registry.
/// Never open or modify an external bibliography to preview a consolidation.
pub(crate) fn tracked_uses(db: &Path, works: &[Reference; 2]) -> Option<[usize; 2]> {
    let registry = Registry::local(db).ok()?;
    if registry.file.with_extension("pending").try_exists().ok()? {
        return None;
    }
    let links = Registry::read(&registry.file).ok()?;
    if links.is_empty() {
        return Some([0, 0]);
    }
    let instance = SqliteStore::export_identity(&registry.db).ok()?;
    if links
        .iter()
        .any(|link| link.instance != instance || link.waiting.is_some())
    {
        return None;
    }
    if links
        .iter()
        .any(|link| link.keys.iter().any(|key| link.owner(key).is_none()))
    {
        return None;
    }
    Some(works.each_ref().map(|work| {
        links
            .iter()
            .filter(|link| {
                link.keys
                    .iter()
                    .any(|key| link.owner(key).is_some_and(|owner| owner.id == work.id.0))
            })
            .count()
    }))
}

fn keys(works: &[Reference]) -> Vec<String> {
    works
        .iter()
        .map(|work| work.citation_key.publication().to_owned())
        .collect()
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn unchanged(path: &Path, expected: &str) -> Outcome<()> {
    if file_digest(path)? == expected {
        Ok(())
    } else {
        Err(EXTERNAL)
    }
}

// An offline destination is not evidence of a failed write.
fn file_digest(path: &Path) -> Outcome<String> {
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
fn replace(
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
pub(crate) struct Registry {
    db: PathBuf,
    file: PathBuf,
    projects: PathBuf,
}

impl Registry {
    pub(crate) fn local(db: &Path) -> Outcome<Self> {
        Self::at(&config::config_dir(), db)
    }

    fn at(root: &Path, db: &Path) -> Outcome<Self> {
        let db = db.canonicalize().map_err(|_| LOCAL)?;
        let id = digest(db.as_os_str().as_encoded_bytes());
        Ok(Self {
            db,
            file: root.join("exports").join(format!("{id}.json")),
            projects: root.join("projects").join(id),
        })
    }

    pub(crate) fn list(&self) -> Outcome<Vec<Link>> {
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
    fn recover(&self) -> Outcome<Vec<Link>> {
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

    fn read(file: &Path) -> Outcome<Vec<Link>> {
        let Some(json) = config::legacy_text(file, LIMIT).map_err(|_| LOCAL)? else {
            return Ok(Vec::new());
        };
        let links: Vec<Link> = serde_json::from_str(&json).map_err(|_| LOCAL)?;
        for link in &links {
            if !link.path.is_absolute()
                || !link
                    .path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case(link.format.extension()))
            {
                return Err(LOCAL);
            }
        }
        Ok(links)
    }

    fn lock(&self) -> Outcome<fs::File> {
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

    fn edit<T>(&self, change: impl FnOnce(&mut Vec<Link>) -> Outcome<T>) -> Outcome<T> {
        let _lock = self.lock()?;
        let mut links = self.recover()?;
        let result = change(&mut links)?;
        self.persist(&links, &self.file)?;
        Ok(result)
    }

    fn persist(&self, links: &[Link], path: &Path) -> Outcome<()> {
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

    pub(crate) fn track(
        &self,
        path: &Path,
        source: Source,
        works: &[Reference],
        export: &quarto::Export,
    ) -> Outcome<Link> {
        if !export.errors().is_empty() || !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err(LOCAL);
        }
        let path = path.canonicalize().map_err(|_| LOCAL)?;
        let current = source.records(&self.db)?;
        let selected = works
            .iter()
            .map(|work| (work.id, work))
            .collect::<BTreeMap<_, _>>();
        if current.len() != works.len()
            || current
                .iter()
                .any(|work| selected.get(&work.id) != Some(&work))
        {
            return Err(SOURCE);
        }
        let keys = keys(works);
        let link = Link {
            instance: SqliteStore::enable_tracked_exports(&self.db).map_err(|_| LIBRARY)?,
            path,
            source,
            format: export.format(),
            digest: digest(export.content().as_bytes()),
            owners: keys
                .iter()
                .cloned()
                .zip(works.iter().map(|w| Some(Owner::from_work(w))))
                .collect(),
            keys,
            waiting: None,
        };
        self.edit(|links| {
            if links.iter().any(|old| old.path == link.path) || projects::owns(self, &link.path)? {
                return Err(LOCAL);
            }
            unchanged(&link.path, &link.digest)?;
            links.push(link.clone());
            Ok(link)
        })
    }

    pub(crate) fn stop(&self, link: &Link) -> Outcome<()> {
        self.edit(|links| {
            let pos = links.iter().position(|old| old == link).ok_or(LOCAL)?;
            links.remove(pos);
            Ok(())
        })
    }

    fn verify_library(&self, link: &Link) -> Outcome<()> {
        if SqliteStore::export_identity(&self.db).map_err(|_| LIBRARY)? != link.instance {
            return Err(LIBRARY);
        }
        Ok(())
    }

    pub(crate) fn run(&self, link: &Link, approval: Option<&str>) -> Outcome<Status> {
        let links = self.list()?;
        if links
            .iter()
            .any(|item| item.path == link.path && item.waiting.is_some())
        {
            return Err("repair36-waiting");
        }
        if !links.contains(link) {
            return Err(LOCAL);
        }
        self.verify_library(link)?;
        if projects::owns(self, &link.path)? {
            return Err(LOCAL);
        }
        unchanged(&link.path, &link.digest)?;
        let works = link.source.records(&self.db)?;
        let export = quarto::prepare_as(&works, link.format).map_err(|_| SOURCE)?;
        if !export.errors().is_empty() {
            return Err(SOURCE);
        }
        let data = export.content().as_bytes();
        let next_digest = digest(data);
        let next_keys = keys(&works);
        let (owners, changed) = link.review(&next_keys, &works);
        let removed: Vec<_> = link
            .keys
            .iter()
            .filter(|key| !next_keys.contains(key))
            .cloned()
            .collect();
        if !removed.is_empty() || !changed.is_empty() {
            // An identical bibliography can be generated from distinct works.
            // Bind approval to both revisions, the destination and its source.
            let token =
                digest(&serde_json::to_vec(&(link, &next_digest, &owners)).map_err(|_| LOCAL)?);
            if approval != Some(token.as_str()) {
                return Ok(Status::Review {
                    digest: token,
                    removed,
                    changed,
                });
            }
        } else if next_digest == link.digest {
            return Ok(Status::Same);
        }
        let _lock = self.lock()?;
        let mut links = self.recover()?;
        let current = links.iter_mut().find(|old| *old == link).ok_or(LOCAL)?;
        if works != current.source.records(&self.db)? {
            return Err(SOURCE);
        }
        self.verify_library(current)?;
        current.digest = next_digest;
        current.keys = next_keys;
        current.owners = owners;
        if current.digest == link.digest {
            // Approval of identical bytes needs a registry-only commit. There
            // is no file transition for interrupted-write recovery to resolve.
            unchanged(&link.path, &link.digest)?;
            self.persist(&links, &self.file)?;
            return Ok(Status::Updated);
        }
        let staged = self.file.with_extension("pending");
        self.persist(&links, &staged)?;
        replace(&link.path, &link.digest, |file| file.write_all(data))?;
        fs::rename(staged, &self.file).map_err(|_| LOCAL)?;
        Ok(Status::Updated)
    }
}
