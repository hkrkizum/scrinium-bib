//! Match parsed rows against one consistent catalog without owning a connection.
use super::{ImportedRecord, Status};
use crate::{
    identifiers::{identity, normalized},
    naming,
};
use reference_domain::{
    Bibliography, CitationKey, Reference, ReferenceId, ReferenceKind, identity::Identity,
    transfer::Source,
};
use std::collections::{HashMap, HashSet};

/// Facts read for one proposed row. The adapter supplies the snapshot, origin
/// and optional batch exclusion used during confirmation.
pub trait Catalog {
    /// Failure reading a snapshot.
    type Error;
    /// Earlier decisions for this exact source and original input.
    fn source(&self) -> Result<Source, Self::Error>;
    /// Return up to three distinct DOI or PMID hits, including trash.
    fn identifiers(&self, identity: &Identity) -> Result<Vec<ReferenceId>, Self::Error>;
    /// Return up to two normalized title hits with compatible or unknown years.
    fn titles(&self, title: &str, year: Option<i32>) -> Result<Vec<ReferenceId>, Self::Error>;
    /// Read a complete bibliography for the proposed target.
    fn load(&self, id: ReferenceId) -> Result<Option<Reference>, Self::Error>;
    /// Check the current trash receipt.
    fn trashed(&self, id: ReferenceId) -> Result<bool, Self::Error>;
    /// Resolve an active consolidation and its receipt.
    fn survivor(&self, id: ReferenceId) -> Result<Option<(ReferenceId, i64)>, Self::Error>;
    /// Check for competing identifiers outside this pair, even in the current batch.
    fn competing(
        &self,
        identity: &Identity,
        donor: ReferenceId,
        survivor: ReferenceId,
    ) -> Result<bool, Self::Error>;
    /// Consult both registered and retired keys.
    fn reserved(&self, key: &str) -> Result<bool, Self::Error>;
}

/// The current catalog match, independent of other proposed rows.
pub struct Candidate {
    /// How the record matched.
    pub status: Status,
    /// The record shown for comparison.
    pub existing: Option<Reference>,
    /// Whether the identifiers support selecting individual fields.
    pub verified: bool,
    /// Original local key and active receipt for a consolidated donor.
    pub merged: Option<(String, i64)>,
}

impl Candidate {
    fn unmatched(status: Status) -> Self {
        Self {
            status,
            existing: None,
            verified: false,
            merged: None,
        }
    }
}

/// Source history takes precedence over identifiers, then title and year.
/// Only an explicit recorded consolidation may redirect an import.
pub fn candidate<C: Catalog>(db: &C, work: &Bibliography) -> Result<Candidate, C::Error> {
    if !work.has_title() {
        return Ok(Candidate::unmatched(Status::Invalid));
    }
    let link = match db.source()? {
        Source::Unseen => None,
        Source::Deleted => return Ok(Candidate::unmatched(Status::Trashed)),
        Source::Unresolved => return Ok(Candidate::unmatched(Status::Ambiguous)),
        Source::Linked(id, exact) => Some((id, exact)),
    };
    let incoming = identity(work);
    let mut ids = db.identifiers(&incoming)?;
    let strong = ids.len() == 1;
    let (id, prior) = if let Some((id, exact)) = link {
        (id, Some(exact))
    } else {
        if ids.is_empty() {
            ids = db.titles(&normalized(&work.title), work.year)?;
        }
        // A history-free match belongs to the entire set, not the first row
        // SQLite happens to return. Never present a guessed update target.
        let id = match ids.as_slice() {
            [] => return Ok(Candidate::unmatched(Status::New)),
            [only] => *only,
            _ => return Ok(Candidate::unmatched(Status::Ambiguous)),
        };
        (id, None)
    };
    let Some(reference) = db.load(id)? else {
        return Ok(Candidate::unmatched(Status::Trashed));
    };
    if db.trashed(id)? {
        if prior.is_some()
            && let Some((target, receipt)) = db.survivor(id)?
            && let Some(survivor) = db.load(target)?
        {
            let stored = identity(&survivor.bibliography);
            let verified = incoming.shares_identifier(&stored)
                && !incoming.conflicts(&stored)
                && !db.competing(&incoming, id, target)?;
            return Ok(Candidate {
                status: Status::Merged,
                existing: Some(survivor),
                verified,
                merged: Some((reference.citation_key.as_str().to_owned(), receipt)),
            });
        }
        return Ok(Candidate {
            existing: Some(reference),
            ..Candidate::unmatched(Status::Trashed)
        });
    }
    // A known donor is not a competing hit against its survivor. A third match is.
    if prior.is_some()
        && ids.len() == 2
        && ids.contains(&id)
        && let Some(&other) = ids.iter().find(|&&other| other != id)
        && db.survivor(other)?.is_some_and(|(target, _)| target == id)
    {
        ids.retain(|&hit| hit == id);
    }
    let stored = identity(&reference.bibliography);
    let inconsistent =
        ids.iter().any(|&other| other != id) || incoming.disagrees(&stored) || stored.contradictory;
    let status = Status::matched(prior, inconsistent, reference.bibliography == *work);
    Ok(Candidate {
        status,
        existing: Some(reference),
        verified: !inconsistent && (prior.is_some() || strong),
        merged: None,
    })
}

/// A catalog match after checking the rest of this input and reserving its key.
pub struct Proposal {
    /// Key to insert or preserve.
    pub key: String,
    /// Result shown to the user.
    pub status: Status,
    /// Snapshot to recheck before writing.
    pub matched: Candidate,
    /// Whether reconciliation is allowed after all file-level checks.
    pub verified: bool,
    /// Whether the exact source record has conflicting identifiers.
    pub conflict: bool,
}

#[derive(Default)]
/// Per-input identity conflicts, requested keys and allocated names.
pub struct Seen {
    origins: HashSet<String>,
    repeated: HashSet<String>,
    keys: HashSet<String>,
    requested: HashSet<String>,
    next: HashMap<String, u64>,
    identities: HashSet<String>,
    // Normalized titles of proposed additions, true if any was undated.
    new_titles: HashMap<String, bool>,
}

impl Seen {
    /// If one source ID, DOI or PMID refers to incompatible works, the first
    /// row is just as uncertain as the later ones. Flag it before choosing keys.
    pub fn in_file(records: &[ImportedRecord]) -> Self {
        let mut seen = Self::default();
        let mut pairs = HashMap::new();
        let mut supplied = HashSet::new();
        let mut source_ids = HashMap::new();
        for record in records {
            // An earlier generated candidate must not consume a later explicit key.
            if let Some(key) = &record.key {
                seen.requested.insert(key.clone());
            }
            let Identity { doi, pmid, .. } = identity(&record.work);
            if let Some(id) = record.source_id.as_deref() {
                if !supplied.insert(id) {
                    seen.repeated.insert(id.to_owned());
                }
                for (name, value) in [("doi", &doi), ("pmid", &pmid)] {
                    if !value.is_empty()
                        && source_ids
                            .insert((id, name), value.clone())
                            .is_some_and(|old| old != *value)
                    {
                        seen.origins.insert(id.to_owned());
                    }
                }
            }
            if doi.is_empty() || pmid.is_empty() {
                continue;
            }
            for (key, value) in [
                (format!("doi:{doi}"), &pmid),
                (format!("pmid:{pmid}"), &doi),
            ] {
                if pairs
                    .insert(key.clone(), value.clone())
                    .is_some_and(|old| old != *value)
                {
                    seen.identities.insert(key);
                }
            }
        }
        seen
    }

    /// Propose one row in input order. None denotes an invalid naming rule.
    pub fn compare<C: Catalog>(
        &mut self,
        db: &C,
        record: &ImportedRecord,
        fingerprint: &str,
        template: &str,
    ) -> Result<Option<Proposal>, C::Error> {
        let origin = record.origin(fingerprint);
        let matched = candidate(db, &record.work)?;
        let mut status = matched.status;
        let existing = &matched.existing;
        let verified = matched.verified;
        let Identity {
            doi,
            pmid,
            contradictory: conflicting,
        } = identity(&record.work);
        // An exact title-only match has no strong identifier but also no
        // conflicting one. Preserve its existing retry behavior.
        let conflict = status == Status::Existing
            && (conflicting
                || (!verified
                    && (!doi.is_empty()
                        || !pmid.is_empty()
                        || existing
                            .as_ref()
                            .is_some_and(|r| identity(&r.bibliography).contradictory))));
        let mut duplicate = !self.origins.insert(origin.to_owned())
            || (status == Status::Changed && self.repeated.contains(origin));
        let title = normalized(&record.work.title);
        for (k, value) in [
            ("doi", doi),
            ("pmid", pmid),
            ("title", format!("{title}:{:?}", record.work.year)),
        ] {
            if !value.is_empty() && !self.identities.insert(format!("{k}:{value}")) {
                duplicate = true;
            }
        }
        // Match lookup's title fallback even before the earlier insertion
        // reaches SQLite. Updates have their own recheck after confirmation.
        if status == Status::New {
            let undated = record.work.year.is_none();
            self.new_titles
                .entry(title)
                .and_modify(|previously_undated| {
                    duplicate |= undated || *previously_undated;
                    *previously_undated |= undated;
                })
                .or_insert(undated);
        }
        if (duplicate || conflicting || record.work.kind == ReferenceKind::Other)
            && matches!(status, Status::New | Status::Changed)
        {
            status = Status::Ambiguous;
        }
        let key = if matches!(status, Status::Existing | Status::Changed | Status::Trashed)
            && let Some(old) = &existing
        {
            old.citation_key.as_str().to_owned()
        } else if let Some(requested) = &record.key
            && CitationKey::new(requested).is_some()
            && !self.keys.contains(requested)
            && !db.reserved(requested)?
        {
            requested.clone()
        } else {
            if status == Status::New && record.key.is_some() {
                status = Status::KeyConflict;
            }
            let (stem, separator) = if template.is_empty() {
                (
                    format!("ref{}", fingerprint.get(..12).unwrap_or(fingerprint)),
                    '-',
                )
            } else {
                let Some(parts) = naming::key_parts(template, &record.work) else {
                    return Ok(None);
                };
                parts
            };
            let number = self.next.entry(stem.clone()).or_insert(1);
            loop {
                let candidate = naming::candidate(&stem, separator, *number);
                *number += 1;
                if !self.requested.contains(&candidate)
                    && !self.keys.contains(&candidate)
                    && !db.reserved(&candidate)?
                {
                    break candidate;
                }
            }
        };
        self.keys.insert(key.clone());
        let verified = verified
            && !conflicting
            && status == matched.status
            && (status != Status::Merged || !self.repeated.contains(origin))
            && record.work.kind != ReferenceKind::Other;
        Ok(Some(Proposal {
            key,
            status,
            matched,
            conflict,
            verified,
        }))
    }
}
