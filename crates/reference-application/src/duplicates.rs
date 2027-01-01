//! Duplicate review without a dependency on a specific library or index.
use crate::identifiers::{identity, normalized};
use reference_domain::{Bibliography, Reference, ReferenceId, identity::Evidence, reconcile};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// Match the same normalized DOI, PMID or dated title as the library search.
pub fn evidence(works: &[Reference; 2]) -> Evidence {
    let [a, b] = works.each_ref().map(|r| &r.bibliography);
    Evidence::compare(a, b, &identity(a), &identity(b), normalized)
}

/// Select a survivor by identity and fill only its missing fields.
pub fn combined(works: &[Reference; 2], keep: ReferenceId) -> Option<Bibliography> {
    let k = works.iter().position(|r| r.id == keep)?;
    evidence(works)
        .mergeable()
        .then(|| reconcile::fill_missing(&works[k].bibliography, &works[1 - k].bibliography))
}

/// A local dismissal expires on a change to either source's identifying fields.
pub fn signature(works: &[Reference; 2]) -> String {
    let mut h = Sha256::new();
    for w in works {
        let b = &w.bibliography;
        h.update(w.id.0.to_le_bytes());
        let ids = identity(b);
        h.update([u8::from(ids.contradictory)]);
        for v in [
            w.citation_key.as_str(),
            &ids.doi,
            &ids.pmid,
            &normalized(&b.title),
            &b.year.map(|y| y.to_string()).unwrap_or_default(),
        ] {
            h.update((v.len() as u64).to_le_bytes());
            h.update(v.as_bytes());
        }
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Independent lookup groups used during duplicate review.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// Shared digital object identifier.
    Doi,
    /// Shared PubMed identifier.
    Pmid,
    /// Matching title and known publication year.
    TitleYear,
}

impl Signal {
    /// Prefer exact identifiers, then dated titles.
    pub const PRIORITY: [Self; 3] = [Self::Doi, Self::Pmid, Self::TitleYear];
}

/// Groups of IDs, enumerated lazily to avoid allocating quadratic pair lists.
pub struct Groups {
    groups: Vec<Vec<i64>>,
    i: usize,
    j: usize,
    // A work belongs to at most one group per signal (DOI, PMID, title/year).
    // Remember completed group memberships instead of every visited pair.
    seen: HashMap<i64, Vec<usize>>,
}

impl Groups {
    /// Request signal groups in reverse visitation order for a stack cursor.
    pub fn scan<E>(
        titles: bool,
        mut load: impl FnMut(Signal, &mut Vec<Vec<i64>>) -> Result<(), E>,
    ) -> Result<Self, E> {
        let mut groups = Vec::new();
        for signal in Signal::PRIORITY.into_iter().rev() {
            if !titles && signal == Signal::TitleYear {
                continue;
            }
            let start = groups.len();
            load(signal, &mut groups)?;
            groups[start..].sort_unstable_by_key(|ids| std::cmp::Reverse(ids.first().copied()));
        }
        Ok(Self {
            groups,
            i: 0,
            j: 1,
            seen: HashMap::new(),
        })
    }

    /// Number of records sharing the current signal in the original scan.
    pub fn group_len(&self) -> usize {
        self.groups.last().map_or(0, Vec::len)
    }

    /// Skip every member of this group for this scan only, including any
    /// lower-priority matches. Never enumerate all pairs in a large group.
    pub fn defer_group(&mut self) {
        if let Some(group) = self.groups.pop() {
            let deferred = group.into_iter().collect::<std::collections::HashSet<_>>();
            for pending in &mut self.groups {
                pending.retain(|id| !deferred.contains(id));
            }
            self.i = 0;
            self.j = 1;
        }
    }

    /// Yield each pair at most once, including when identifier groups overlap.
    pub fn next_ids(&mut self) -> Option<[i64; 2]> {
        while let Some(group) = self.groups.last() {
            if self.j >= group.len() {
                self.i += 1;
                self.j = self.i + 1;
            }
            if self.i + 1 >= group.len() {
                let group_id = self.groups.len();
                for id in self.groups.pop()? {
                    self.seen.entry(id).or_default().push(group_id);
                }
                self.i = 0;
                self.j = 1;
                continue;
            }
            let ids = [group[self.i], group[self.j]];
            self.j += 1;
            if let (Some(a), Some(b)) = (self.seen.get(&ids[0]), self.seen.get(&ids[1]))
                && a.iter().any(|group| b.contains(group))
            {
                continue;
            }
            return Some(ids);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlapping_groups_preserve_priority_without_retaining_every_pair() {
        let mut scan = Groups {
            groups: vec![vec![1, 2, 513], vec![2, 3, 513], (1..=512).collect()],
            i: 0,
            j: 1,
            seen: Default::default(),
        };
        for first in 1..=512 {
            for second in first + 1..=512 {
                assert_eq!(scan.next_ids(), Some([first, second]));
            }
        }
        assert!(scan.seen.len() <= 512, "retained {}", scan.seen.len());
        assert_eq!(scan.next_ids(), Some([2, 513]));
        assert_eq!(scan.next_ids(), Some([3, 513]));
        assert_eq!(scan.next_ids(), Some([1, 513]));
        assert_eq!(scan.next_ids(), None);
        assert!(scan.seen.len() <= 513);
    }
}
