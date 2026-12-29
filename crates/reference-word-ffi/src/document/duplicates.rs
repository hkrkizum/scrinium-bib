//! An explicit review of document-local, uncited copies. A stale Cited
//! flag alone never authorizes a removal. Never touch the master list.

use super::{Automation, Blocked, HashMap, HashSet, Scan, Target, xml};

#[derive(PartialEq, Eq)]
pub(crate) struct Duplicate {
    pub(crate) remove: String,
    pub(crate) keep: String,
    pub(crate) title: String,
    raw: String,
}

impl<T: Automation> Scan<T> {
    // Called only after the session planner validated all tags and bindings.
    fn duplicates(&self) -> Result<Vec<Duplicate>, Blocked> {
        let snapshot = self.resolve()?;
        let sites = snapshot.citation_sites()?;
        // Protect every spelling of a cited tag, but require an exact native
        // match before treating the retained copy as authoritative.
        let used: HashSet<_> = sites.groups.into_iter().flatten().collect();
        let folded: HashSet<_> = sites
            .first_use
            .iter()
            .map(|tag| tag.to_ascii_lowercase())
            .collect();
        let mut groups = HashMap::new();
        for (index, source) in snapshot.sources.iter().enumerate() {
            if source.managed.is_some() {
                groups
                    .entry(&source.fingerprint)
                    .or_insert_with(Vec::new)
                    .push(index);
            }
        }
        let mut pairs = vec![];
        for (i, source) in snapshot.sources.iter().enumerate() {
            let Some(record) = &source.managed else {
                continue;
            };
            if folded.contains(&source.tag.to_ascii_lowercase()) {
                continue;
            }
            // No guessing between several records with the same metadata.
            let &[first, second] = groups[&source.fingerprint].as_slice() else {
                continue;
            };
            let j = if first == i { second } else { first };
            let other = &snapshot.sources[j];
            let Some(active) = &other.managed else {
                continue;
            };
            if record.library_id == active.library_id || !used.contains(other.tag.as_str()) {
                continue;
            }
            let Some(work) = xml::duplicate_candidate(&self.xml[i])? else {
                continue;
            };
            let reference = work
                .reference(record.reference_id)
                .map_err(|_| Blocked::SourceChanged)?;
            if reference
                != xml::work(&self.xml[j])?
                    .reference(record.reference_id)
                    .map_err(|_| Blocked::SourceChanged)?
            {
                continue;
            }
            pairs.push(Duplicate {
                remove: source.tag.clone(),
                keep: other.tag.clone(),
                title: reference.bibliography.title,
                raw: self.xml[i].clone(),
            });
        }
        Ok(pairs)
    }
}

impl<T: Automation> Target<T> {
    pub(crate) fn review_duplicates(&self) -> Result<Vec<Duplicate>, Blocked> {
        let scan = self.checked()?;
        let pairs = scan.duplicates()?;
        self.last.set(Some(scan.data));
        Ok(pairs)
    }

    pub(crate) fn remove_duplicate(&self, approved: &Duplicate) -> Result<(), Blocked> {
        let scan = self.checked()?;
        if !scan.duplicates()?.contains(approved) {
            return Err(Blocked::DocumentChanged);
        }
        let mut expected = scan.data;
        let index = expected
            .sources
            .iter()
            .position(|s| s.tag == approved.remove)
            .ok_or(Blocked::MissingSource)?;
        let item = self
            .sources()?
            .item(u32::try_from(index + 1).map_err(|_| Blocked::MissingSource)?)?;
        if item.flag("Cited")? || item.text("XML")? != approved.raw {
            return Err(Blocked::SourceChanged);
        }
        let caret = self.selection()?;
        if caret.position("Start")? != expected.start || caret.position("End")? != expected.end {
            return Err(Blocked::CursorMoved);
        }
        item.delete_source(self.live()?)?;
        expected.sources.remove(index);
        let after = self.scan()?.data;
        if after != expected {
            return Err(Blocked::DocumentChanged);
        }
        self.last.set(Some(after));
        Ok(())
    }
}
