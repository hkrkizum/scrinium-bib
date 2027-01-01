//! Shared publication identity checks and repair candidates for Quarto,
//! Word and Writer. Display labels are never used as identity evidence.
use super::{CHANGED, KEY, Outcome, Project, SOURCE};
use reference_application::{
    PdfFilter, SearchFilter, SearchRequest, SearchSort,
    identifiers::{doi as normalized_doi, pmid as normalized_pmid},
};
use reference_citation::quarto;
use reference_domain::{Reference, ReferenceId};
use reference_storage::SqliteStore;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashMap, path::Path};

type Candidate = (String, Option<ReferenceId>);
const BAD: &str = "record-error";

impl Project {
    /// Load only the still-valid associations for inspection. A mismatch
    /// appears as a missing entry for both repair and the portable record.
    pub(crate) fn verified_references(&self, db: &Path) -> Outcome<Vec<Reference>> {
        self.verify_identity(db)?;
        if self.ids.len() != self.keys.len() {
            return Err(KEY);
        }
        let mut expected = HashMap::with_capacity(self.ids.len());
        for (&id, key) in self.ids.iter().zip(&self.keys) {
            let native = self.source_key(key);
            if expected
                .insert(id, native)
                .is_some_and(|prior| prior != native)
            {
                return Err(KEY);
            }
        }
        let mut rows = SqliteStore::read_available(db, &self.ids).map_err(|_| SOURCE)?;
        rows.retain(|work| {
            expected.get(&work.id).copied() == Some(work.citation_key.publication())
        });
        Ok(rows)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub(crate) key: String,
    pub(crate) csl: Value,
}

impl Entry {
    pub(crate) fn new(key: &str, work: &Reference) -> Outcome<Self> {
        let output = quarto::prepare(std::slice::from_ref(work)).map_err(|_| BAD)?;
        if !output.errors().is_empty() {
            return Err(BAD);
        }
        let data: Vec<Value> = serde_json::from_str(output.json()).map_err(|_| BAD)?;
        let csl = data.into_iter().next().ok_or(BAD)?;
        Ok(Self {
            key: key.to_owned(),
            csl,
        })
    }

    pub(crate) fn valid(&self) -> bool {
        self.key.len() <= 8192
            && quarto::valid_key(&self.key)
            && self.csl["title"]
                .as_str()
                .is_some_and(|v| !v.trim().is_empty() && v.len() <= 16384)
            && self.csl["id"].as_str().is_some_and(quarto::valid_key)
            && ["DOI", "PMID"].iter().all(|k| {
                self.csl.get(k).is_none_or(|v| {
                    v.as_str().is_some_and(|s| {
                        !s.trim().is_empty() && s.len() <= 16384 && !s.chars().any(char::is_control)
                    })
                })
            })
    }
}

// Never substitute another library's work for a public ID, even if DOI,
// PMID and title all match. Only legacy entries lacking a public ID can
// offer a unique candidate from a strong identifier and a matching title.
pub(crate) fn match_entries(db: &Path, entries: &[Entry]) -> Outcome<Vec<Candidate>> {
    let mut by_id = HashMap::<&str, Vec<usize>>::new();
    let mut by_title = HashMap::<&str, Vec<usize>>::new();
    let mut matched = vec![None; entries.len()];
    for (i, e) in entries.iter().enumerate() {
        if e.csl.is_null() {
            continue;
        }
        let title = e.csl["title"].as_str().ok_or(BAD)?.trim();
        let native = e.csl["id"].as_str().ok_or(BAD)?;
        if reference_domain::citation_token(&e.key).is_some() && e.key != native {
            // A published public ID and the embedded CSL identity disagree.
            continue;
        }
        if reference_domain::citation_token(native).is_some() {
            by_id.entry(native).or_default().push(i);
        } else if e.csl.get("DOI").is_some() || e.csl.get("PMID").is_some() {
            by_title.entry(title).or_default().push(i);
        }
    }
    SqliteStore::visit_identities(db, |id, key, title, doi, pmid| {
        let indices = by_id.get(key).into_iter().chain(by_title.get(title.trim()));
        for &i in indices.flatten() {
            let data = &entries[i].csl;
            if data["title"].as_str().map(str::trim) != Some(title.trim()) {
                continue;
            }
            if let Some(expected) = data["DOI"].as_str()
                && doi.map(normalized_doi) != Some(normalized_doi(expected))
            {
                continue;
            }
            if data["PMID"].as_str().is_some_and(|expected| {
                Some(normalized_pmid(expected)) != pmid.map(normalized_pmid)
            }) {
                continue;
            }
            matched[i] = Some(if matched[i].is_some() { None } else { Some(id) });
        }
    })
    .map_err(|_| "sync-library")?;
    Ok(entries
        .iter()
        .zip(matched)
        .map(|(e, id)| (e.key.clone(), id.flatten()))
        .collect())
}

pub(crate) const CHOICES: usize = 50;

// Keep just the ordered IDs until a page is requested. Never discard a whole
// criterion because it produced more matches than fit on the first page.
pub(crate) fn search(db: &Path, term: &str) -> Outcome<Vec<ReferenceId>> {
    if term.trim().is_empty() {
        return Err("repair-query");
    }
    let mut ids = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for filter in [
        SearchFilter::CitationKey(term),
        SearchFilter::Doi(term),
        SearchFilter::Pmid(term),
        SearchFilter::TitleContains(term),
        SearchFilter::AuthorContains(term),
    ] {
        let request = SearchRequest {
            filter,
            sort: SearchSort::Registration,
            offset: 0,
            limit: u32::MAX,
            generation: 0,
        };
        match SqliteStore::read_batch_index(db, request, None, PdfFilter::All) {
            Ok(Some(list)) => {
                for id in list.ids {
                    if seen.insert(id) {
                        ids.push(id);
                    }
                }
            }
            Ok(None) => return Err("repair-query"),
            Err(_) => return Err("sync-library"),
        }
    }
    if ids.is_empty() {
        return Err("repair-none");
    }
    Ok(ids)
}

pub(crate) fn candidates(db: &Path, ids: &[ReferenceId], page: usize) -> Outcome<Vec<Reference>> {
    let from = page.saturating_mul(CHOICES);
    let slice = ids
        .get(from..ids.len().min(from.saturating_add(CHOICES)))
        .filter(|s| !s.is_empty())
        .ok_or(CHANGED)?;
    SqliteStore::read_selection(db, slice).map_err(|_| CHANGED)
}
