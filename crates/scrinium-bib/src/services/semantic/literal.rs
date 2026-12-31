//! Resolve the library query before intersecting the requested scope.
use super::Failure;
use crate::contracts::{Query, Scope};
use reference_domain::{Author, Reference, ReferenceId};
use reference_storage::SqliteStore;
use std::{
    collections::HashSet,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) fn resolve(
    path: &Path,
    query: &Query,
    ids: Option<&[ReferenceId]>,
    filtered: bool,
) -> Result<Vec<ReferenceId>, Failure> {
    if !filtered && let Some(ids) = ids {
        return Ok(ids.to_vec());
    }
    let mut q = query.clone();
    if !filtered {
        q.scope = Scope::All;
        q.term.clear();
        q.pdf = Default::default();
    }
    q.limit = u32::MAX;
    q.offset = 0;
    let label = match q.scope {
        Scope::All => None,
        Scope::Label(id) => Some(id),
        Scope::Trash => return Err(Failure::Trash),
    };
    let mut list = SqliteStore::read_batch_index(path, q.request(), label, q.pdf)
        .map_err(|_| Failure::Database)?
        .ok_or(Failure::Stale)?;
    if let Some(ids) = ids {
        let set: HashSet<_> = ids.iter().copied().collect();
        list.ids.retain(|id| set.contains(id));
    }
    Ok(list.ids)
}

pub(crate) fn matching(value: &str, needle: &str) -> Option<String> {
    let folded = value.to_lowercase();
    let first = folded.find(needle)?;
    let offset = folded[..first].chars().count().saturating_sub(56);
    Some(value.chars().skip(offset).take(144).collect())
}

pub(crate) fn paper_match(paper: &Reference, needle: &str, brief: bool) -> Option<String> {
    let b = &paper.bibliography;
    let hit = matching(&b.title, needle).or_else(|| matching(b.abstract_text.as_deref()?, needle));
    if brief || hit.is_some() {
        return hit;
    }
    let year = b.year.map(|y| y.to_string());
    [
        b.container_title.as_deref(),
        b.doi.as_deref(),
        b.pmid.as_deref(),
        year.as_deref(),
        paper.citation_key.public_id(),
        Some(paper.citation_key.label()),
    ]
    .into_iter()
    .flatten()
    .chain(b.metadata.iter().map(|f| f.value.as_str()))
    .find_map(|s| matching(s, needle))
    .or_else(|| {
        b.authors.iter().find_map(|author| match author {
            Author::Person { family, given } => matching(&format!("{family} {given}"), needle),
            Author::Organization(name) => matching(name, needle),
        })
    })
}

pub(crate) struct PaperMatch {
    pub work: ReferenceId,
    pub title: String,
    pub detail: String,
}

pub(crate) fn papers(
    path: &Path,
    ids: &[ReferenceId],
    needle: &str,
    brief: bool,
    limit: usize,
    stop: &AtomicBool,
) -> Result<Vec<PaperMatch>, Failure> {
    let mut rows = Vec::new();
    for group in ids.chunks(128) {
        if stop.load(Ordering::Acquire) {
            return Err(Failure::Stopped);
        }
        for paper in SqliteStore::read_selection(path, group).map_err(|_| Failure::Stale)? {
            if let Some(detail) = paper_match(&paper, needle, brief) {
                rows.push(PaperMatch {
                    work: paper.id,
                    title: paper.bibliography.title,
                    detail,
                });
                if rows.len() >= limit {
                    return Ok(rows);
                }
            }
        }
    }
    Ok(rows)
}
