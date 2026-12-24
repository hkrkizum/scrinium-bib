//! Frozen manuscript order and page locators, independent of a live query.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    io,
    path::Path,
};

use reference_citation::{
    catalog::valid_revision,
    quarto::public_field,
    validation::{valid_id, valid_locale},
};
use reference_domain::{Author, Bibliography, CitationKey, Reference, ReferenceId};
use reference_storage::SqliteStore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::saved_views::Origin;

/// Includes repeated citations. This is also the upper bound for a single site.
pub(crate) const MAX_WORKS: usize = 1000;

/// Indices where a new citation site starts. The first site is implicit.
pub(crate) type Sites = BTreeSet<usize>;

/// Generate a library-local identifier independent of a display name.
pub(crate) fn new_identity() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Pin the order, locators and style revision without copying library records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Paper {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) identity: Option<String>,
    pub(crate) entries: Vec<Entry>,
    pub(crate) style: String,
    pub(crate) revision: String,
    pub(crate) locale: String,
    pub(crate) origin: Option<Origin>,
}

/// The ID is the only join key. The spelling is retained for review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub(crate) id: i64,
    pub(crate) key: String,
    pub(crate) page: String,
    /// Absent on older manuscripts: all citations belong to one group.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) new_site: bool,
    fingerprint: String,
}

/// A comparison for explicit approval. Departures keep their place and
/// additions remain separate until the user chooses to apply a change.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Review {
    pub(crate) works: Vec<Reference>,
    pub(crate) pages: Vec<String>,
    pub(crate) sites: Sites,
    pub(crate) missing: Vec<String>,
    pub(crate) changed: Vec<String>,
    pub(crate) renamed: Vec<(String, String)>,
    pub(crate) departed: Vec<String>,
    pub(crate) added: Vec<Reference>,
}

impl Paper {
    /// Validate the entire selection before reading or replacing a manuscript.
    pub(crate) fn valid(&self) -> bool {
        let mut ids = HashMap::new();
        let mut group = HashSet::new();
        let mut keys = HashSet::new();
        (1..=MAX_WORKS).contains(&self.entries.len())
            && self.identity.as_deref().is_none_or(|id| {
                id.len() == 32
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            })
            && valid_id(&self.style)
            && valid_revision(&self.revision)
            && (self.locale.is_empty() || valid_locale(&self.locale))
            && self.origin.as_ref().is_none_or(Origin::valid)
            && self.entries.iter().enumerate().all(|(i, entry)| {
                if entry.new_site {
                    if i == 0 {
                        return false;
                    }
                    group.clear();
                }
                let identity = (&entry.key, &entry.fingerprint);
                let consistent = match ids.insert(entry.id, identity) {
                    Some(earlier) => earlier == identity,
                    None => keys.insert(&entry.key),
                };
                consistent
                    && entry.id > 0
                    && group.insert(entry.id)
                    && CitationKey::new(&entry.key).is_some()
                    && !entry.page.contains(char::is_control)
                    && valid_revision(&entry.fingerprint)
            })
    }

    /// Save each occurrence in order with its own optional page locator.
    pub(crate) fn capture(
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
                key: work.citation_key.as_str().into(),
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

    /// Compare the saved order against one read-only database snapshot. An
    /// unavailable source (`None`) is distinct from a live, empty selection.
    pub(crate) fn review(&self, path: &Path, live: Option<&[ReferenceId]>) -> io::Result<Review> {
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
                let key = work.citation_key.as_str();
                if key != entry.key {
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
/// A valid library setting with no live source or identifying data.
pub(crate) fn sample_paper() -> Paper {
    Paper {
        identity: None,
        entries: vec![Entry {
            id: 1,
            key: "example".into(),
            page: "145".into(),
            new_site: false,
            fingerprint: "1".repeat(64),
        }],
        style: "http://www.zotero.org/styles/apa".into(),
        revision: "a".repeat(64),
        locale: "en-US".into(),
        origin: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_application::{
        EditOutcome, ListStore, ReferenceEditor, ReferenceStore, TrashStore,
    };
    use reference_domain::{MetadataField, ReferenceKind};
    use std::collections::BTreeSet;

    type Test = Result<(), Box<dyn std::error::Error>>;

    fn bibliographic_data() -> Bibliography {
        Bibliography {
            kind: ReferenceKind::Book,
            title: "Synthetic bibliography".into(),
            authors: vec![Author::Organization("Fictional Archive".into())],
            year: Some(2024),
            container_title: None,
            doi: None,
            pmid: None,
            abstract_text: Some("Unpublished abstract".into()),
            metadata: vec![MetadataField {
                name: "research-notes".into(),
                value: "Personal note".into(),
                author: None,
            }],
        }
    }

    fn capture(works: &[Reference], pages: &[String]) -> Option<Paper> {
        Paper::capture(
            works,
            pages,
            &Sites::new(),
            "style-id",
            &"b".repeat(64),
            "ja-JP",
            None,
        )
    }

    #[test]
    fn review_after_restart_keeps_the_22nd_reference_and_page_even_after_reordering() -> Test {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("book.sqlite3");
        let mut db = SqliteStore::open(&path)?;
        for index in 1..=26 {
            let mut data = bibliographic_data();
            data.title = format!("Study {index}");
            db.insert(
                &CitationKey::new(format!("key{index}")).ok_or("key")?,
                &data,
            )?
            .ok_or("duplicate")?;
        }
        let mut works = db.list()?;
        let new = works.pop().ok_or("new")?;
        let mut pages = vec![String::new(); works.len()];
        pages[21] = "145-148".into();
        works.swap(0, 21);
        pages.swap(0, 21);
        let mut paper = capture(&works, &pages).ok_or("capture")?;
        paper.origin = Some(Origin::View("Current".into()));
        let text = toml::to_string(&paper)?;
        for private in [
            "Study",
            "Fictional",
            "Personal note",
            "Unpublished abstract",
        ] {
            assert!(!text.contains(private));
        }
        let mut updated = works[0].bibliography.clone();
        updated.title = "Updated title".into();
        assert!(matches!(
            db.replace(&works[0], &updated)?,
            EditOutcome::Updated
        ));
        drop(db);
        let saved: Paper = toml::from_str(&text)?;
        assert_eq!(paper, saved);
        let live = (2..=26).map(ReferenceId).collect::<Vec<_>>();
        let reviewed = saved.review(&path, Some(&live))?;
        works[0].bibliography = updated;
        assert_eq!(reviewed.works, works);
        assert_eq!(reviewed.pages, pages);
        assert_eq!(reviewed.changed, ["key22"]);
        assert_eq!(reviewed.departed, ["key1"]);
        assert_eq!(reviewed.added, [new]);
        assert!(reviewed.renamed.is_empty() && reviewed.missing.is_empty());
        assert_eq!(saved.review(&path, Some(&live))?, reviewed);
        assert!(saved.review(&path, None)?.departed.is_empty());
        assert_eq!(saved.review(&path, Some(&[]))?.departed.len(), 25);
        assert!(saved.review(&path, Some(&[ReferenceId(99)])).is_err());
        assert!(saved.review(&path, Some(&[ReferenceId(1); 2])).is_err());
        assert!(saved.review(&path, Some(&[ReferenceId(0)])).is_err());
        Ok(())
    }

    #[test]
    fn merge_and_permanent_deletion_never_reassign_page_locators() -> Test {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("papers.sqlite3");
        let mut db = SqliteStore::open(&path)?;
        let data = bibliographic_data();
        for key in ["original", "duplicate"] {
            db.insert(&CitationKey::new(key).ok_or("key")?, &data)?
                .ok_or("duplicate key")?;
        }
        let works = db.list()?;
        let paper = capture(&works, &["iii".into(), "206".into()]).ok_or("capture")?;
        let pair = db
            .duplicate_scan()?
            .next_pair(&mut db, &BTreeSet::new())?
            .ok_or("pair")?;
        let undo = db.merge_duplicate(&pair, works[0].id)?;
        let merged = paper.review(&path, None)?;
        assert_eq!(merged.missing, ["duplicate"]);
        assert_eq!(merged.pages, ["iii"]);
        assert_eq!(merged.works.len(), 1);
        assert!(paper.review(&path, Some(&[works[1].id])).is_err());
        db.undo_duplicate_merge(&undo)?;
        assert_eq!(paper.review(&path, None)?.pages, ["iii", "206"]);
        db.move_to_trash(&[works[0].id])?;
        let receipt = db
            .list_rows(&[works[0].id], true)?
            .first()
            .and_then(|row| row.trash)
            .ok_or("receipt")?;
        db.delete_permanently(&[receipt])?;
        let mut renamed = paper;
        renamed.entries[1].key = "old-key".into();
        let review = renamed.review(&path, None)?;
        assert_eq!(review.missing, ["original"]);
        assert_eq!(review.pages, ["206"]);
        assert_eq!(review.renamed, [("old-key".into(), "duplicate".into())]);
        assert!(review.changed.is_empty());
        Ok(())
    }

    #[test]
    fn public_bibliographic_changes_affect_the_fingerprint_but_notes_do_not() {
        let mut data = bibliographic_data();
        let old = fingerprint(&data);
        data.abstract_text = None;
        data.metadata[0].value.clear();
        data.metadata.push(MetadataField {
            name: "url".into(),
            value: "Private profile".into(),
            author: Some(0),
        });
        data.metadata.push(MetadataField {
            name: "unrecognized-import-tag".into(),
            value: "Private source text".into(),
            author: None,
        });
        assert_eq!(old, fingerprint(&data));
        data.metadata.push(MetadataField {
            name: "pages".into(),
            value: "17-20".into(),
            author: None,
        });
        let with_pages = fingerprint(&data);
        assert_ne!(old, with_pages);
        data.authors.push(Author::Person {
            family: "Ab".into(),
            given: "C".into(),
        });
        let author = fingerprint(&data);
        assert_ne!(author, with_pages);
        data.authors[1] = Author::Person {
            family: "A".into(),
            given: "bC".into(),
        };
        assert_ne!(author, fingerprint(&data));
        let before = fingerprint(&data);
        data.metadata.push(MetadataField {
            name: "docket-number".into(),
            value: "A-12".into(),
            author: None,
        });
        assert_ne!(before, fingerprint(&data));
    }

    #[test]
    fn invalid_manuscripts_never_hide_a_truncated_selection() -> Test {
        let mut paper = sample_paper();
        assert!(paper.valid());
        let unknown = format!("extra = 1\n{}", toml::to_string(&paper)?);
        assert!(toml::from_str::<Paper>(&unknown).is_err());
        paper.origin = Some(Origin::View(" ".into()));
        assert!(!paper.valid());
        paper.origin = None;
        let works = (1..=1001)
            .map(|id| {
                Ok(Reference {
                    id: ReferenceId(id),
                    citation_key: CitationKey::new(format!("study{id}")).ok_or("key")?,
                    bibliography: bibliographic_data(),
                })
            })
            .collect::<Result<Vec<_>, &'static str>>()?;
        let pages = vec![String::new(); works.len()];
        assert!(capture(&works[..1000], &pages[..1000]).is_some());
        assert!(capture(&works, &pages).is_none());
        assert!(capture(&works[..1], &pages).is_none());
        assert!(capture(&[], &[]).is_none());
        assert!(capture(&works[..1], &["bad\nlocator".into()]).is_none());
        paper.entries.push(paper.entries[0].clone());
        assert!(!paper.valid());
        paper.entries[0].id = 2;
        assert!(!paper.valid());
        paper.entries[0].key = "other".into();
        assert!(paper.valid());
        paper.entries[0].fingerprint.clear();
        assert!(!paper.valid());
        Ok(())
    }
}
