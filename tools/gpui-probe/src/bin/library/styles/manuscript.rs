//! Preserve per-work manuscript choices across a fresh library read.

use reference_domain::Reference;
use std::collections::{HashMap, HashSet};

pub(super) fn current(path: &std::path::Path, work: &Reference) -> bool {
    reference_storage::SqliteStore::read_selection(path, &[work.id])
        .is_ok_and(|found| found.as_slice() == std::slice::from_ref(work))
}

pub(super) struct Manuscript {
    pub(super) works: Vec<Reference>,
    pub(super) pages: Vec<String>,
    pub(super) item: usize,
    pub(super) added: Vec<String>,
    pub(super) removed: Vec<String>,
}

pub(super) fn reconcile(
    previous: &[Reference],
    pages: &[String],
    item: usize,
    incoming: Vec<Reference>,
) -> Result<Manuscript, &'static str> {
    let invalid = "styles-pick";
    let active = previous.get(item).map(|r| r.id);
    if incoming.is_empty()
        || previous.len() != pages.len()
        || (!previous.is_empty() && active.is_none())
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
    let mut added = Vec::new();
    let mut removed = Vec::new();
    for (old, page) in previous.iter().zip(pages) {
        if !seen.insert(old.id) {
            return Err(invalid);
        }
        if let Some(record) = fresh.remove(&old.id) {
            // A different citation key for this ID can mean a replaced database.
            if old.citation_key != record.citation_key {
                return Err(invalid);
            }
            works.push(record);
            locators.push(page.clone());
        } else {
            removed.push(old.citation_key.as_str().to_owned());
        }
    }
    for id in order {
        if let Some(record) = fresh.remove(&id) {
            if !previous.is_empty() {
                added.push(record.citation_key.as_str().to_owned());
            }
            works.push(record);
            locators.push(String::new());
        }
    }
    let item = works
        .iter()
        .position(|row| Some(row.id) == active)
        .unwrap_or(0);
    Ok(Manuscript {
        works,
        pages: locators,
        item,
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
