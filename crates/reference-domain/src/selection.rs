//! Publication snapshots independent of how a client retrieves them.
use crate::Reference;
use std::{borrow::Cow, collections::HashMap};

/// Preserve first occurrence order when the persistence and rendering APIs
/// need one record per ID. Conflicting copies must never be silently combined.
pub fn distinct(works: &[Reference]) -> Option<Cow<'_, [Reference]>> {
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
