//! Frozen manuscript order and page locators, independent of a live query.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    io,
    path::Path,
};

use reference_citation::quarto::public_field;
use reference_domain::{Author, Bibliography, Reference, ReferenceId};
use reference_storage::SqliteStore;
use sha2::{Digest, Sha256};

#[cfg(any(test, feature = "test-support"))]
pub use crate::config::sample_paper;
use crate::config::{Entry, Origin};
pub use crate::config::{MAX_WORKS, Paper};

/// Indices where a new citation site starts. The first site is implicit.
pub type Sites = BTreeSet<usize>;

/// Generate a library-local identifier independent of a display name.
pub fn new_identity() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// A comparison for explicit approval. Departures keep their place and
/// additions remain separate until the user chooses to apply a change.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Review {
    pub works: Vec<Reference>,
    pub pages: Vec<String>,
    pub sites: Sites,
    pub missing: Vec<String>,
    pub changed: Vec<String>,
    pub renamed: Vec<(String, String)>,
    pub departed: Vec<String>,
    pub added: Vec<Reference>,
}

impl Paper {
    /// Save each occurrence in order with its own optional page locator.
    pub fn capture(
        works: &[Reference],
        pages: &[String],
        sites: &Sites,
        style: &str,
        revision: &str,
        locale: &str,
        origin: Option<Origin>,
    ) -> Option<Self> {
        if works.len() != pages.len()
            || works.len() > MAX_WORKS
            || sites.last().is_some_and(|i| *i >= works.len())
        {
            return None;
        }
        let entries = works
            .iter()
            .zip(pages)
            .enumerate()
            .map(|(i, (work, page))| Entry {
                new_site: sites.contains(&i),
                id: work.id.0,
                key: work.citation_key.publication().into(),
                page: page.clone(),
                fingerprint: fingerprint(&work.bibliography),
            })
            .collect();
        let paper = Self {
            identity: None,
            entries,
            style: style.into(),
            revision: revision.into(),
            locale: locale.into(),
            origin,
        };
        paper.valid().then_some(paper)
    }

    // A locator is approved for a specific occurrence, including repeated works.
    pub(crate) fn matches_works(&self, works: &[Reference]) -> bool {
        self.entries.len() == works.len()
            && self.entries.iter().zip(works).all(|(entry, work)| {
                entry.id == work.id.0
                    && entry.key == work.citation_key.publication()
                    && entry.fingerprint == fingerprint(&work.bibliography)
            })
    }

    /// Compare the saved order against one read-only database snapshot. An
    /// unavailable source (`None`) is distinct from a live, empty selection.
    pub fn review(&self, path: &Path, live: Option<&[ReferenceId]>) -> io::Result<Review> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid or stale selection");
        if !self.valid() || live.is_some_and(|ids| ids.len() > MAX_WORKS) {
            return Err(invalid());
        }
        let mut saved = HashSet::new();
        let mut ids: Vec<_> = self
            .entries
            .iter()
            .map(|e| ReferenceId(e.id))
            .filter(|id| saved.insert(*id))
            .collect();
        let mut current = HashSet::new();
        for &id in live.unwrap_or_default() {
            if id.0 <= 0 || !current.insert(id) {
                return Err(invalid());
            }
            if !saved.contains(&id) {
                ids.push(id);
            }
        }
        let mut active: HashMap<_, _> = SqliteStore::read_available(path, &ids)
            .map_err(io::Error::other)?
            .into_iter()
            .map(|work| (work.id, work))
            .collect();
        let mut review = Review::default();
        let mut seen = HashSet::new();
        let mut boundary = false;
        for entry in &self.entries {
            boundary |= entry.new_site;
            let id = ReferenceId(entry.id);
            let first = seen.insert(id);
            let Some(work) = active.get(&id) else {
                if current.contains(&id) {
                    return Err(invalid());
                }
                if first {
                    review.missing.push(entry.key.clone());
                }
                continue;
            };
            if first {
                let key = work.citation_key.publication();
                if key != entry.key {
                    // A replacement database can reuse both a row number and
                    // a local spelling. Never offer its pages to another work.
                    if reference_domain::citation_token(&entry.key).is_some() {
                        return Err(invalid());
                    }
                    // Legacy spellings can only change after explicit review.
                    review.renamed.push((entry.key.clone(), key.into()));
                }
                if entry.fingerprint != fingerprint(&work.bibliography) {
                    review.changed.push(key.into());
                }
                if live.is_some() && !current.contains(&id) {
                    review.departed.push(key.into());
                }
            }
            if boundary && !review.works.is_empty() {
                review.sites.insert(review.works.len());
            }
            boundary = false;
            review.works.push(work.clone());
            review.pages.push(entry.page.clone());
        }
        for id in &ids[saved.len()..] {
            review.added.push(active.remove(id).ok_or_else(invalid)?);
        }
        Ok(review)
    }
}

// Length prefixes preserve component boundaries across platforms and releases.
// Only public citation fields participate. Do not persist text or hash private
// notes, abstracts, arbitrary imported fields or author-specific metadata.
fn fingerprint(data: &Bibliography) -> String {
    let mut hash = Sha256::new();
    let mut add = |name: &str, value: &str| {
        for part in [name, value] {
            hash.update((part.len() as u64).to_le_bytes());
            hash.update(part.as_bytes());
        }
    };
    add("kind", data.kind.as_str());
    add("title", &data.title);
    if let Some(year) = data.year {
        add("year", &year.to_string());
    }
    for (name, value) in [
        ("container", &data.container_title),
        ("doi", &data.doi),
        ("pmid", &data.pmid),
    ] {
        if let Some(text) = value {
            add(name, text);
        }
    }
    for author in &data.authors {
        match author {
            Author::Organization(name) => add("organization", name),
            Author::Person { family, given } => {
                add("family", family);
                add("given", given);
            }
        }
    }
    for field in &data.metadata {
        if field.author.is_none() && public_field(&field.name) {
            add(&field.name, &field.value);
        }
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests;
