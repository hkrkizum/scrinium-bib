//! Shared citation ordering and identity checks for native fields and CSL.
//! Each host resolves its own tags or library identifiers before rendering.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

/// Group members as supplied by the host, including locators or tag spelling.
#[derive(Debug, Eq, PartialEq)]
pub struct Plan<T> {
    /// One ordered group per range, in document order.
    pub groups: Vec<Vec<T>>,
    /// One representative per cited work, before any style-specific sorting.
    pub first_use: Vec<T>,
}

/// Validate unique nonzero range IDs and one occurrence of each work per
/// group. Later groups may cite a work again. A document with no sites is
/// valid before its first insertion. Individual groups cannot be empty.
pub fn plan<T: Clone, K: Eq + Hash>(
    sites: impl IntoIterator<Item = (u64, Vec<T>)>,
    identity: impl Fn(&T) -> K,
) -> Option<Plan<T>> {
    let mut ranges = HashSet::new();
    let mut last_site = HashMap::new();
    let mut groups = Vec::new();
    let mut first_use = Vec::new();
    for (id, group) in sites {
        if id == 0 || !ranges.insert(id) || group.is_empty() {
            return None;
        }
        for item in &group {
            match last_site.insert(identity(item), id) {
                Some(previous) if previous == id => return None,
                None => first_use.push(item.clone()),
                Some(_) => {}
            }
        }
        groups.push(group);
    }
    Some(Plan { groups, first_use })
}
