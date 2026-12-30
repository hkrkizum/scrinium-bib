//! Check reference revisions before publishing or refreshing a selection.
use reference_domain::Reference;
use reference_storage::SqliteStore;
use std::{borrow::Cow, collections::HashMap, path::Path};

/// Preserve first occurrence order when the persistence and rendering APIs
/// need one record per ID. Conflicting copies must never be silently combined.
pub(crate) fn distinct(works: &[Reference]) -> Option<Cow<'_, [Reference]>> {
    let mut first = HashMap::new();
    for work in works {
        if first.insert(work.id, work).is_some_and(|old| old != work) {
            return None;
        }
    }
    if first.len() == works.len() {
        return Some(Cow::Borrowed(works));
    }
    Some(Cow::Owned(
        works
            .iter()
            .filter(|work| first.remove(&work.id).is_some())
            .cloned()
            .collect(),
    ))
}

/// Require a nonempty selection whose stored records still match the snapshot.
pub(crate) fn unchanged(db: &Path, works: &[Reference]) -> bool {
    let Some(works) = distinct(works) else {
        return false;
    };
    let ids = works.iter().map(|r| r.id).collect::<Vec<_>>();
    !ids.is_empty()
        && SqliteStore::read_selection(db, &ids).is_ok_and(|rows| rows.as_slice() == works.as_ref())
}
