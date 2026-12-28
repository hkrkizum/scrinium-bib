//! Preserve per-work manuscript choices across a fresh library read.

use crate::papers::{MAX_WORKS, Sites};
use reference_domain::{Reference, ReferenceId};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

pub(super) fn current(path: &std::path::Path, work: &Reference) -> bool {
    reference_storage::SqliteStore::read_selection(path, &[work.id])
        .is_ok_and(|found| found.as_slice() == std::slice::from_ref(work))
}

pub(super) struct Manuscript {
    pub(super) works: Vec<Reference>,
    pub(super) pages: Vec<String>,
    pub(super) sites: Sites,
    pub(super) item: usize,
    pub(super) added: Vec<String>,
    pub(super) removed: Vec<String>,
}

impl Manuscript {
    /// Start an appended selection in its own citation site. Already cited
    /// works keep their sites and the first addition becomes the focus.
    pub(super) fn separate_additions(&mut self) {
        if !self.added.is_empty() {
            self.item = self.works.len() - self.added.len();
            if self.item > 0 {
                self.sites.insert(self.item);
            }
        }
    }
}

/// Preserve first occurrence order when the persistence and rendering APIs
/// need one record per ID. Conflicting copies must never be silently combined.
pub(super) fn distinct(works: &[Reference]) -> Option<Cow<'_, [Reference]>> {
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

/// A reference can only occur once per citation site.
pub(super) fn valid_sites(works: &[Reference], sites: &Sites) -> bool {
    if sites.contains(&0) || sites.last().is_some_and(|i| *i >= works.len()) {
        return false;
    }
    let mut group = HashSet::new();
    works.iter().enumerate().all(|(i, work)| {
        if sites.contains(&i) {
            group.clear();
        }
        group.insert(work.id)
    })
}

#[derive(Clone, Copy, Debug)]
pub(super) enum SiteEdit {
    Repeat,
    Split,
    Join,
    Remove,
}

impl SiteEdit {
    pub(super) fn available(self, works: &[Reference], sites: &Sites, i: usize) -> bool {
        if i >= works.len() {
            return false;
        }
        match self {
            Self::Repeat => works.len() < MAX_WORKS,
            Self::Remove => works.len() > 1,
            Self::Split => i > 0 && !sites.contains(&i),
            Self::Join => {
                let mut joined = sites.clone();
                joined.remove(&i) && valid_sites(works, &joined)
            }
        }
    }

    pub(super) fn apply(
        self,
        works: &mut Vec<Reference>,
        pages: &mut Vec<String>,
        sites: &mut Sites,
        i: usize,
    ) -> Option<usize> {
        if works.len() != pages.len() || !self.available(works, sites, i) {
            return None;
        }
        match self {
            Self::Repeat => {
                sites.insert(works.len());
                works.push(works[i].clone());
                pages.push(String::new());
                return Some(works.len() - 1);
            }
            Self::Split => {
                sites.insert(i);
            }
            Self::Join => {
                sites.remove(&i);
            }
            Self::Remove => {
                works.remove(i);
                pages.remove(i);
                // A removed first member hands the site to its successor.
                // Consecutive boundaries coalesce when a site becomes empty.
                *sites = sites
                    .iter()
                    .map(|&start| if start > i { start - 1 } else { start })
                    .filter(|&start| start > 0 && start < works.len())
                    .collect();
            }
        }
        Some(i.min(works.len() - 1))
    }
}

pub(super) fn reconcile(
    previous: &[Reference],
    pages: &[String],
    item: usize,
    incoming: Vec<Reference>,
) -> Result<Manuscript, &'static str> {
    reconcile_sites(previous, pages, &Sites::new(), item, incoming)
}

pub(super) fn reconcile_sites(
    previous: &[Reference],
    pages: &[String],
    starts: &Sites,
    item: usize,
    incoming: Vec<Reference>,
) -> Result<Manuscript, &'static str> {
    if !valid_sites(previous, starts) {
        return Err("styles-pick");
    }
    reconcile_rows(
        previous
            .iter()
            .map(|row| (row.id, row.citation_key.as_str())),
        pages,
        starts,
        item,
        incoming,
    )
}

/// A discarded draft uses only the IDs and keys in its checkpoint. Keep
/// bibliographic corrections from the fresh database snapshot.
pub(super) fn reconcile_rows<'a>(
    previous: impl ExactSizeIterator<Item = (ReferenceId, &'a str)>,
    pages: &[String],
    starts: &Sites,
    item: usize,
    incoming: Vec<Reference>,
) -> Result<Manuscript, &'static str> {
    let invalid = "styles-pick";
    if incoming.is_empty()
        || previous.len() != pages.len()
        || (!pages.is_empty() && item >= pages.len())
    {
        return Err(invalid);
    }
    let order: Vec<_> = incoming.iter().map(|r| r.id).collect();
    let mut fresh: HashMap<_, _> = incoming.into_iter().map(|r| (r.id, r)).collect();
    if fresh.len() != order.len() {
        return Err(invalid);
    }
    let mut seen = HashSet::new();
    let mut works = Vec::with_capacity(order.len());
    let mut locators = Vec::with_capacity(order.len());
    let mut sites = Sites::new();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut active = 0;
    let mut boundary = false;
    for (i, ((id, key), page)) in previous.zip(pages).enumerate() {
        boundary |= starts.contains(&i);
        let first = seen.insert(id);
        if let Some(record) = fresh.get(&id) {
            // A different citation key for this ID can mean a replaced database.
            if key != record.citation_key.as_str() {
                return Err(invalid);
            }
            if i == item {
                active = works.len();
            }
            if boundary && !works.is_empty() {
                sites.insert(works.len());
            }
            boundary = false;
            works.push(record.clone());
            locators.push(page.clone());
        } else if first {
            removed.push(key.to_owned());
        }
    }
    for id in order {
        if !seen.contains(&id)
            && let Some(record) = fresh.remove(&id)
        {
            if !pages.is_empty() {
                added.push(record.citation_key.as_str().to_owned());
            }
            works.push(record);
            locators.push(String::new());
        }
    }
    if works.len() > MAX_WORKS {
        return Err("paper-limit");
    }
    Ok(Manuscript {
        works,
        pages: locators,
        sites,
        item: active,
        added,
        removed,
    })
}

#[cfg(test)]
mod tests {
    use super::reconcile;
    use crate::styles::model::samples;

    type Test = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn corrections_require_the_same_active_record_even_outside_the_main_filter() -> Test {
        use reference_application::Library;
        use reference_storage::SqliteStore;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.sqlite3");
        let mut library = Library::new(SqliteStore::open(&path)?);
        let work = samples(Some(0))?.remove(0);
        let id = library.register("One", &work.bibliography)?;
        let original = SqliteStore::read_selection(&path, &[id])?.remove(0);
        assert!(super::current(&path, &original));
        let mut different = original.clone();
        different.bibliography.title = "A different title".into();
        assert!(!super::current(&path, &different));
        library.move_to_trash(&[id])?;
        assert!(!super::current(&path, &original));
        assert!(!super::current(&dir.path().join("missing"), &original));
        Ok(())
    }

    #[test]
    fn reload_keeps_order_current_work_and_locators_by_stable_id_after_corrections() -> Test {
        let mut fresh = samples(None)?;
        fresh.truncate(2);
        let original = vec![fresh[1].clone(), fresh[0].clone()];
        fresh[0].bibliography.title = "A corrected".into();
        let loaded = reconcile(&original, &["".into(), "145".into()], 1, fresh)?;
        assert_eq!(loaded.works[0], original[0]);
        assert_eq!(loaded.works[1].bibliography.title, "A corrected");
        assert_eq!(loaded.item, 1);
        assert_eq!(loaded.pages, ["", "145"]);
        assert!(loaded.added.is_empty() && loaded.removed.is_empty());
        Ok(())
    }

    #[test]
    fn membership_diff_names_departures_and_additions_and_appends_only_new_members() -> Test {
        let rows = samples(None)?;
        let old = vec![rows[1].clone(), rows[0].clone(), rows[2].clone()];
        let fresh = vec![rows[3].clone(), rows[0].clone(), rows[1].clone()];
        let loaded = reconcile(&old, &["90".into(), "15".into(), "8".into()], 2, fresh)?;
        assert_eq!(
            loaded.works,
            [rows[1].clone(), rows[0].clone(), rows[3].clone()]
        );
        assert_eq!(loaded.pages, ["90", "15", ""]);
        assert_eq!(loaded.item, 0);
        assert_eq!(loaded.removed, [rows[2].citation_key.as_str()]);
        assert_eq!(loaded.added, [rows[3].citation_key.as_str()]);
        Ok(())
    }

    #[test]
    fn invalid_snapshots_never_retarget_locators_or_silently_load_examples() -> Test {
        let rows = samples(None)?;
        let original = &rows[..1];
        let fresh = vec![rows[0].clone()];
        assert!(reconcile(original, &[], 0, fresh.clone()).is_err());
        let pages = &["99".into()];
        assert!(reconcile(original, pages, 0, vec![]).is_err());
        let duplicates = vec![rows[0].clone(), rows[0].clone()];
        assert!(reconcile(original, pages, 0, duplicates).is_err());
        let mut duplicate_id = fresh;
        duplicate_id[0].citation_key = rows[1].citation_key.clone();
        assert!(reconcile(original, pages, 0, duplicate_id).is_err());
        let first = reconcile(&[], &[], 0, rows.clone())?;
        assert_eq!(first.works, rows);
        assert!(first.pages.iter().all(String::is_empty));
        assert!(first.added.is_empty() && first.removed.is_empty());
        Ok(())
    }
}

#[cfg(test)]
mod site_tests {
    use super::*;
    use crate::styles::model::samples;
    type Test = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn edit_boundaries_and_repeated_citations_without_moving_locators_to_another_work() -> Test {
        let mut works = samples(None)?;
        works.truncate(3);
        let mut pages = ["145", "42", "78"].map(str::to_owned).to_vec();
        let mut sites = Default::default();
        let mut edit =
            |action: SiteEdit, index| action.apply(&mut works, &mut pages, &mut sites, index);
        assert_eq!(edit(SiteEdit::Repeat, 0), Some(3));
        assert_eq!(edit(SiteEdit::Join, 3), None);
        assert_eq!(edit(SiteEdit::Split, 2), Some(2));
        assert_eq!(edit(SiteEdit::Join, 3), Some(3));
        assert_eq!(edit(SiteEdit::Split, 3), Some(3));
        assert_eq!(sites, [2, 3].into());
        assert_eq!(works[0], works[3]);
        assert_eq!(pages, ["145", "42", "78", ""]);
        pages[3] = "177".into();
        let mut fresh = works[..3].to_vec();
        fresh.reverse();
        let read = reconcile_sites(&works, &pages, &sites, 3, fresh)?;
        assert_eq!(read.item, 3);
        assert_eq!(read.pages, pages);
        assert_eq!(read.sites, sites);
        assert_eq!(
            SiteEdit::Remove.apply(&mut works, &mut pages, &mut sites, 2),
            Some(2)
        );
        assert_eq!(sites, [2].into());
        assert_eq!(pages, ["145", "42", "177"]);
        assert_eq!(
            SiteEdit::Remove.apply(&mut works, &mut pages, &mut sites, 0),
            Some(0)
        );
        assert_eq!(sites, [1].into());
        assert_eq!(pages, ["42", "177"]);
        assert_eq!(
            SiteEdit::Remove.apply(&mut works, &mut pages, &mut sites, 0),
            Some(0)
        );
        assert!(sites.is_empty());
        assert_eq!(
            SiteEdit::Remove.apply(&mut works, &mut pages, &mut sites, 0),
            None
        );
        Ok(())
    }
}
