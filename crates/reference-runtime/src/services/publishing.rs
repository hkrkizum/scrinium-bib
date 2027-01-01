//! Explicit output links, with external edit detection and scoped consent.
mod destination;
pub mod projects;
#[cfg(test)]
use self::destination::EXTERNAL;
use self::destination::{LIBRARY, LOCAL, Owner, Owners, SOURCE, digest, keys, replace, unchanged};
pub use self::destination::{Link, Outcome, Registry, Source};
use super::batch;
use crate::config;
#[cfg(test)]
use crate::policy::Origin;
use reference_citation::quarto;
use reference_domain::{Reference, ReferenceId};
use reference_storage::SqliteStore;
#[cfg(test)]
use std::io;
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::Write,
    path::Path,
};
#[cfg(test)]
mod tests;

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

/// Result of a tracked refresh, including the state of its registry entry.
#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    /// Output and registry agree on the new revision.
    Updated,
    /// The output was replaced. The next registry read will verify its digest.
    TrackingPending,
    /// No change was necessary.
    Same,
    /// Approval is required before any change can be made.
    Review {
        digest: String,
        removed: Vec<String>,
        changed: Vec<Reassignment>,
    },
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
pub struct Reassignment {
    pub key: String,
    pub previous: Option<Owner>,
    pub next: Owner,
}

impl Link {
    /// Live membership may change even when the edited paper was not part of
    /// the previous output. A static paper list is invalidated on settings saves.
    pub fn affected(&self, batch: &config::changes::Batch) -> bool {
        if self.pending() || batch.all {
            return true;
        }
        match &self.source {
            Source::Live(_) => !batch.papers.is_empty() || !batch.attachments.is_empty(),
            Source::Fixed(ids) => ids
                .iter()
                .any(|id| batch.papers.contains(&ReferenceId(*id))),
            Source::Paper(_) => self.keys.iter().any(|key| {
                self.owner(key)
                    .is_none_or(|owner| batch.papers.contains(&ReferenceId(owner.id)))
            }),
        }
    }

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
pub fn publish(request: &crate::contracts::PublishRequest) -> Outcome<projects::Published> {
    match request.locator.as_deref() {
        Some(page) => {
            projects::publish_with(&request.db, &request.target, &request.ids, Some(page))
        }
        None => projects::publish(&request.db, &request.target, &request.ids),
    }
}

/// Count published occurrences using only the device's committed registry.
/// Never open or modify an external bibliography to preview a consolidation.
pub fn tracked_uses(db: &Path, works: &[Reference; 2]) -> Option<[usize; 2]> {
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

impl Registry {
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
        // Enforce the same file contract on both sides of the registry.
        if !destination::compatible(&path, export.format()) {
            return Err(LOCAL);
        }
        let expected = quarto::prepare_as(works, export.format()).map_err(|_| SOURCE)?;
        if !expected.errors().is_empty() || expected.content() != export.content() {
            return Err(SOURCE);
        }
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

    pub fn stop(&self, link: &Link) -> Outcome<()> {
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

    /// Refresh a link with optional consent for a specific reviewed revision.
    pub fn run(&self, link: &Link, approval: Option<&str>) -> Outcome<Status> {
        self.run_with(link, approval, |data| {
            replace(&link.path, &link.digest, |file| file.write_all(data))
        })
    }

    fn run_with(
        &self,
        link: &Link,
        approval: Option<&str>,
        write: impl FnOnce(&[u8]) -> Outcome<()>,
    ) -> Outcome<Status> {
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
        let retained: HashSet<_> = next_keys.iter().collect();
        let removed: Vec<_> = link
            .keys
            .iter()
            .filter(|key| !retained.contains(*key))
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
        write(data)?;
        // The file is already committed. Leave the pending revision for
        // recover() to verify on the next read without repeating the write.
        if fs::rename(staged, &self.file).is_err() {
            return Ok(Status::TrackingPending);
        }
        Ok(Status::Updated)
    }
}
