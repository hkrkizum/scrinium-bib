//! Explicit duplicate review. Only the current pair loads full bibliographies.
//! No files are moved, opened or deleted when consolidating attachments.
//! Undo verifies the bytes before taking the SQLite write lock.
pub(crate) mod history;
pub use self::history::Merge;
use crate::index::{contradictory, identifiers};
use crate::{
    Result, SqliteStore, index,
    migration::check_schema,
    records::{read_records, replace_in},
    writers,
};
use reference_application::EditOutcome;
use reference_domain::{Bibliography, Reference, ReferenceId, reconcile};
use rusqlite::{Transaction, params};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};

use self::history::STALE;

/// Independent matching signals, including contradictory known identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Evidence {
    /// Matching normalized digital object identifiers.
    pub doi: bool,
    /// Matching nonempty PubMed identifiers.
    pub pmid: bool,
    /// Same normalized title and known year.
    pub title_year: bool,
    /// A known pair of identifiers disagrees. Consolidation is not allowed.
    pub conflict: bool,
}
fn evidence(a: &Bibliography, b: &Bibliography) -> Evidence {
    let (d1, p1) = identifiers(a);
    let (d2, p2) = identifiers(b);
    let disagree = |x: &str, y: &str| !x.is_empty() && !y.is_empty() && x != y;
    Evidence {
        doi: !d1.is_empty() && d1 == d2,
        pmid: !p1.is_empty() && p1 == p2,
        title_year: a.year.is_some()
            && a.year == b.year
            && !a.title.trim().is_empty()
            && index::normalized(&a.title) == index::normalized(&b.title),
        conflict: contradictory(a) || contradictory(b) || disagree(&d1, &d2) || disagree(&p1, &p2),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Links {
    labels: Vec<(i64, String, String)>,
    files: Vec<(i64, String)>,
    trash: Option<i64>,
}
fn links(tx: &Transaction<'_>, id: i64) -> Result<Links> {
    let labels=tx.prepare("SELECT l.id,l.kind,l.name FROM work_labels wl JOIN labels l ON l.id=wl.label_id WHERE wl.work_id=?1 ORDER BY l.id")?
        .query_map([id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    let files=tx.prepare("SELECT id,json_array(role,mode,name,path,sha256,origin) FROM attachments WHERE work_id=?1 ORDER BY id")?
        .query_map([id],|r|Ok((r.get(0)?,r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let trash = tx.query_row(
        "SELECT (SELECT id FROM trash WHERE work_id=?1)",
        [id],
        |row| row.get(0),
    )?;
    Ok(Links {
        labels,
        files,
        trash,
    })
}

/// Immutable, comparable preview of two works and all associations being changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    works: [Reference; 2],
    links: [Links; 2],
}

impl Pair {
    fn load(tx: &Transaction<'_>, ids: [i64; 2]) -> Result<Option<Self>> {
        let rows = read_records(tx, "WHERE w.id IN (?1,?2)", "w.id", ids)?;
        let Ok(works) = rows.try_into() else {
            return Ok(None);
        };
        Ok(Some(Self {
            works,
            links: [links(tx, ids[0])?, links(tx, ids[1])?],
        }))
    }
    fn validate(&self, tx: &Transaction<'_>) -> Result<()> {
        let now = Self::load(tx, [self.works[0].id.0, self.works[1].id.0])?;
        if now.as_ref() != Some(self) {
            return Err(STALE);
        }
        Ok(())
    }
    /// Both source records in stable ID order.
    pub fn works(&self) -> &[Reference; 2] {
        &self.works
    }
    /// Number of classifications and PDFs per work.
    pub fn counts(&self) -> [(usize, usize); 2] {
        self.links
            .each_ref()
            .map(|x| (x.labels.len(), x.files.len()))
    }
    /// Signals that caused this pair to be proposed.
    pub fn evidence(&self) -> Evidence {
        evidence(&self.works[0].bibliography, &self.works[1].bibliography)
    }
    /// A local dismissal expires on a change to either source's identifying fields.
    pub fn signature(&self) -> String {
        let mut h = Sha256::new();
        for w in &self.works {
            let b = &w.bibliography;
            h.update(w.id.0.to_le_bytes());
            let (d, p) = identifiers(b);
            h.update([u8::from(contradictory(b))]);
            for v in [
                w.citation_key.as_str(),
                &d,
                &p,
                &index::normalized(&b.title),
                &b.year.map(|y| y.to_string()).unwrap_or_default(),
            ] {
                h.update((v.len() as u64).to_le_bytes());
                h.update(v.as_bytes());
            }
        }
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
    /// Preview how filling missing fields affects the surviving work.
    pub fn combined(&self, keep: ReferenceId) -> Option<Bibliography> {
        let k = self.works.iter().position(|r| r.id == keep)?;
        let proof = self.evidence();
        if proof.conflict || !(proof.doi || proof.pmid || proof.title_year) {
            return None;
        }
        Some(reconcile::fill_missing(
            &self.works[k].bibliography,
            &self.works[1 - k].bibliography,
        ))
    }
}

/// Groups of IDs, enumerated lazily to avoid allocating quadratic pair lists.
pub struct Scan {
    groups: Vec<Vec<i64>>,
    i: usize,
    j: usize,
    // A work belongs to at most one group per signal (DOI, PMID, title/year).
    // Remember completed group memberships instead of every visited pair.
    seen: HashMap<i64, Vec<usize>>,
}

impl Scan {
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

    fn next_ids(&mut self) -> Option<[i64; 2]> {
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
    /// Resolve a pair on the current snapshot, skipping removed or dismissed works.
    pub fn next_pair(
        &mut self,
        store: &mut SqliteStore,
        excluded: &BTreeSet<String>,
    ) -> Result<Option<Pair>> {
        let tx = store.db.transaction()?;
        while let Some(ids) = self.next_ids() {
            let Some(pair) = Pair::load(&tx, ids)? else {
                continue;
            };
            let e = pair.evidence();
            if (e.doi || e.pmid || e.title_year)
                && pair.links.iter().all(|l| l.trash.is_none())
                && !excluded.contains(&pair.signature())
            {
                tx.commit()?;
                return Ok(Some(pair));
            }
        }
        tx.commit()?;
        Ok(None)
    }
}

/// A short-lived receipt for reversing the last consolidation without losing subsequent edits.
#[derive(Debug, Clone)]
pub struct Undo {
    before: Pair,
    after: Pair,
    keep: usize,
}

// Walk the three existing indexes in key/rowid order. Only a title
// needs a year lookup. No ordered group_concat or text-encoded ID lists.
const SIGNALS: [&str; 3] = [
    "SELECT s.title,w.year,s.id FROM search_index s CROSS JOIN works w ON w.id=s.id
     WHERE s.title>'' AND w.year IS NOT NULL AND s.id NOT IN (SELECT work_id FROM trash)
     ORDER BY s.title,s.id",
    "SELECT pmid,0,id FROM search_index WHERE pmid>'' AND id NOT IN (SELECT work_id FROM trash)
     ORDER BY pmid,id",
    "SELECT doi,0,id FROM search_index WHERE doi>'' AND id NOT IN (SELECT work_id FROM trash)
     ORDER BY doi,id",
];

fn append_groups(tx: &Transaction<'_>, sql: &str, groups: &mut Vec<Vec<i64>>) -> Result<()> {
    let first = groups.len();
    let mut statement = tx.prepare(sql)?;
    let mut rows = statement.query([])?;
    let mut previous = Vec::new();
    let mut years = HashMap::<i64, Vec<i64>>::new();
    let mut single = None;
    while let Some(row) = rows.next()? {
        let rusqlite::types::ValueRef::Text(key) = row.get_ref(0)? else {
            return Err(STALE);
        };
        let year: i64 = row.get(1)?;
        let id: i64 = row.get(2)?;
        if key != previous {
            groups.extend(
                years
                    .drain()
                    .map(|(_, ids)| ids)
                    .filter(|ids| ids.len() > 1),
            );
            previous.clear();
            previous.extend_from_slice(key);
            // Most identifiers occur just once. Defer allocation until a repeat.
            single = Some((year, id));
        } else {
            if let Some((first_year, first_id)) = single.take() {
                years.entry(first_year).or_default().push(first_id);
            }
            years.entry(year).or_default().push(id);
        }
    }
    groups.extend(years.into_values().filter(|ids| ids.len() > 1));
    // The cursor pops from the end: prefer the earliest work within a signal.
    groups[first..].sort_unstable_by_key(|ids| std::cmp::Reverse(ids[0]));
    Ok(())
}

impl SqliteStore {
    /// Find matching identifiers and titles without reading abstracts or PDFs.
    pub fn duplicate_scan(&mut self) -> Result<Scan> {
        self.scan_groups(true)
    }

    /// Ignore title-only groups and review just DOI or PMID matches.
    pub fn duplicate_identifiers(&mut self) -> Result<Scan> {
        self.scan_groups(false)
    }

    fn scan_groups(&mut self, titles: bool) -> Result<Scan> {
        let tx = self.db.transaction()?;
        crate::migration::sync_index(&tx)?;
        let mut groups = Vec::new();
        for sql in SIGNALS.into_iter().skip(usize::from(!titles)) {
            append_groups(&tx, sql, &mut groups)?;
        }
        tx.commit()?;
        Ok(Scan {
            groups,
            i: 0,
            j: 1,
            seen: HashMap::new(),
        })
    }

    /// Fill the survivor's gaps, add memberships, reparent PDFs, and trash the
    /// other record without recycling its key or erasing its import history.
    pub fn merge_duplicate(&mut self, pair: &Pair, keep: ReferenceId) -> Result<Undo> {
        let combined = pair.combined(keep).ok_or(STALE)?;
        let k = usize::from(pair.works[1].id == keep);
        let other = pair.works[1 - k].id;
        let tx = writers::foreground(&mut self.db)?;
        check_schema(&tx, false)?;
        pair.validate(&tx)?;
        if pair.links.iter().any(|l| l.trash.is_some())
            || !matches!(
                replace_in(&tx, &pair.works[k], &combined)?,
                EditOutcome::Updated
            )
        {
            return Err(STALE);
        }
        tx.execute("INSERT INTO work_labels SELECT ?1,label_id FROM work_labels WHERE work_id=?2 ON CONFLICT DO NOTHING",params![keep.0,other.0])?;
        // A collision of source identities must roll the entire merge back.
        tx.execute(
            "UPDATE attachments SET work_id=?1 WHERE work_id=?2",
            params![keep.0, other.0],
        )?;
        tx.execute("INSERT INTO trash(work_id) VALUES(?1)", [other.0])?;
        history::record(
            &tx,
            &pair.works[1 - k],
            &pair.works[k],
            pair.links[1 - k].files.len(),
        )?;
        let after = Pair::load(&tx, [pair.works[0].id.0, pair.works[1].id.0])?.ok_or(STALE)?;
        tx.commit()?;
        Ok(Undo {
            before: pair.clone(),
            after,
            keep: k,
        })
    }

    /// Undo only if both records, classifications, trash receipt and files still match.
    pub fn undo_duplicate_merge(&mut self, undo: &Undo) -> Result<()> {
        for file in self.attachments(undo.after.works[undo.keep].id)? {
            if !file.path.as_os_str().is_empty()
                && (file.missing
                    || file.sha256.as_deref() != Some(&crate::attachments::digest(&file.path)?))
            {
                return Err(STALE);
            }
        }
        let tx = writers::foreground(&mut self.db)?;
        check_schema(&tx, false)?;
        undo.after.validate(&tx)?;
        let k = undo.keep;
        let kept = &undo.before.works[k];
        let donor = &undo.before.works[1 - k];
        if !matches!(
            replace_in(&tx, &undo.after.works[k], &kept.bibliography)?,
            EditOutcome::Updated
        ) {
            return Err(STALE);
        }
        for label in &undo.after.links[k].labels {
            if !undo.before.links[k].labels.contains(label) {
                tx.execute(
                    "DELETE FROM work_labels WHERE work_id=?1 AND label_id=?2",
                    params![kept.id.0, label.0],
                )?;
            }
        }
        for (id, _) in &undo.before.links[1 - k].files {
            tx.execute(
                "UPDATE attachments SET work_id=?1 WHERE id=?2 AND work_id=?3",
                params![donor.id.0, id, kept.id.0],
            )?;
        }
        tx.execute(
            "DELETE FROM trash WHERE work_id=?1 AND id=?2",
            params![donor.id.0, undo.after.links[1 - k].trash],
        )?;
        history::undo(&tx, undo.after.links[1 - k].trash, donor.id.0, kept.id.0)?;
        undo.before.validate(&tx)?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_groups_preserve_priority_without_retaining_every_pair() {
        let mut scan = Scan {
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

    #[test]
    fn duplicate_preparation_needs_no_sqlite_sort_or_concatenated_group() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let mut store = SqliteStore::open(directory.path().join("large"))?;
        let tx = store.db.transaction()?;
        tx.execute_batch("WITH RECURSIVE nums(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM nums WHERE i < 4096)
        INSERT INTO works(citation_key,kind,title,year) SELECT 'k'||i,'report','Study',2000+i%3 FROM nums;")?;
        crate::migration::sync_index(&tx)?;
        tx.commit()?;
        let mut scan = store.duplicate_scan()?;
        assert_eq!(scan.group_len(), 1366);
        let pair = scan.next_pair(&mut store, &BTreeSet::new())?.ok_or(STALE)?;
        assert_eq!(pair.works().each_ref().map(|w| w.id.0), [1, 4]);
        for sql in SIGNALS {
            let mut stmt = store.db.prepare(sql)?;
            let mut rows = stmt.query([])?;
            while rows.next()?.is_some() {}
            drop(rows);
            assert_eq!(stmt.get_status(rusqlite::StatementStatus::Sort), 0);
        }
        Ok(())
    }
}
