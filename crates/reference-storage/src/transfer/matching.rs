use super::plan::{CONFLICT, PreviewRow, Status, digest, format_name};
use crate::index::{contradictory, identifiers};
use crate::{Result, index, records::read_records};
use reference_domain::{Bibliography, CitationKey, Reference, ReferenceKind};
use reference_import::{Format, ImportedRecord};
use rusqlite::{Connection, params};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Seen {
    origins: HashSet<String>,
    repeated: HashSet<String>,
    keys: HashSet<String>,
    requested: HashSet<String>,
    next: HashMap<String, u64>,
    identities: HashSet<String>,
    // Normalized titles of proposed additions, true if any was undated.
    new_titles: HashMap<String, bool>,
}

fn ambiguous_ids(work: &Bibliography, other: &Bibliography) -> bool {
    let (a, b) = identifiers(work);
    let (c, d) = identifiers(other);
    (!a.is_empty() && !c.is_empty() && a != c) || (!b.is_empty() && !d.is_empty() && b != d)
}

// NUL cannot occur in parsed input. Keep the historical digest for records
// that do not refer to BibTeX declarations, including all other formats.
fn fingerprint(record: &ImportedRecord) -> String {
    if record.string_bindings.is_empty() {
        return digest(record.raw.as_bytes());
    }
    let mut content = record.raw.clone();
    for (key, value) in &record.string_bindings {
        content.push('\0');
        content.push_str(key);
        content.push('\0');
        content.push_str(value);
    }
    digest(content.as_bytes())
}

#[derive(Default)]
struct History {
    latest_matches: bool,
    ever_matched: bool,
}

enum Source {
    Unseen,
    Linked(i64, bool),
    Deleted,
    Unresolved,
}

// A reused source number is not an identity. Once the user has separated
// records, replay only an unambiguous exact match to a current source version.
// Include tombstones and earlier versions when checking for an ambiguous match.
fn history(db: &Connection, origin: &str, hash: &str, exclude: Option<i64>) -> Result<Source> {
    let mut statement = db.prepare_cached(
        "SELECT work_id,fingerprint=?2 FROM import_lines
         WHERE origin=?1 AND decision IN ('add','update','keep') AND batch IS NOT ?3
         ORDER BY batch DESC,position DESC",
    )?;
    let mut works = HashMap::new();
    for row in statement.query_map(params![origin, hash, exclude], |r| {
        Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, bool>(1)?))
    })? {
        let (id, same) = row?;
        let state = works.entry(id).or_insert(History {
            latest_matches: same,
            ..History::default()
        });
        state.ever_matched |= same;
    }
    if works.len() > 1 {
        works.retain(|_, state| state.ever_matched);
        if works.len() != 1 || works.values().any(|state| !state.latest_matches) {
            return Ok(Source::Unresolved);
        }
    }
    Ok(match works.into_iter().next() {
        Some((Some(id), state)) => Source::Linked(id, state.latest_matches),
        Some((None, _)) => Source::Deleted,
        None => Source::Unseen,
    })
}

fn lookup(
    db: &Connection,
    work: &Bibliography,
    origin: &str,
    hash: &str,
    exclude_additions: Option<i64>,
) -> Result<(Status, Option<Reference>, bool)> {
    let link = match history(db, origin, hash, exclude_additions)? {
        Source::Unseen => None,
        Source::Deleted => return Ok((Status::Trashed, None, false)),
        Source::Unresolved => return Ok((Status::Ambiguous, None, false)),
        Source::Linked(id, exact) => Some((id, exact)),
    };
    let (doi, pmid) = identifiers(work);
    let mut ids = db
        .prepare_cached(
            "SELECT id FROM (
                SELECT id FROM search_index WHERE doi=?1 AND doi<>''
                UNION SELECT id FROM search_index WHERE pmid=?2 AND pmid<>''
             ) AS hit WHERE ?3 IS NULL OR NOT EXISTS (
                SELECT 1 FROM import_lines WHERE batch=?3 AND work_id=hit.id AND decision='add'
             ) LIMIT 3",
        )?
        .query_map(params![doi, pmid, exclude_additions], |row| {
            row.get::<_, i64>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let strong = ids.len() == 1;
    let (id, prior) = if let Some((id, exact)) = link {
        (id, Some(exact))
    } else {
        if ids.is_empty() {
            ids = db.prepare_cached(
                "SELECT w.id FROM works w WHERE w.id IN (SELECT id FROM search_index WHERE title=?1)
                 AND (w.year IS ?2 OR w.year IS NULL OR ?2 IS NULL)
                 AND (?3 IS NULL OR NOT EXISTS (
                   SELECT 1 FROM import_lines WHERE batch=?3 AND work_id=w.id AND decision='add'
                 )) LIMIT 2",
            )?.query_map(
                params![index::normalized(&work.title), work.year, exclude_additions],
                |r| r.get(0)
            )?.collect::<rusqlite::Result<Vec<_>>>()?;
        }
        let Some(&id) = ids.first() else {
            return Ok((Status::New, None, false));
        };
        (id, None)
    };
    let existing = read_records(db, "WHERE w.id=?1", "w.id", [id])?.pop();
    let Some(reference) = &existing else {
        return Ok((Status::Trashed, None, false));
    };
    // An explicit survivor with just its own merged donor is still a
    // unique match. A third hit or a reused trash entry stays ambiguous.
    if prior.is_some()
        && ids.len() == 2
        && ids.contains(&id)
        && let Some(&other) = ids.iter().find(|&&other| other != id)
        && crate::duplicates::history::target(db, other)?.is_some_and(|(target, _)| target == id)
    {
        ids.retain(|&hit| hit == id);
    }
    let inconsistent = ids.iter().any(|&other| other != id)
        || ambiguous_ids(work, &reference.bibliography)
        || contradictory(&reference.bibliography);
    let status = if db
        .prepare_cached("SELECT 1 FROM trash WHERE work_id=?1")?
        .exists([id])?
    {
        Status::Trashed
    } else if prior == Some(true) {
        Status::Existing
    } else if inconsistent {
        Status::Ambiguous
    } else if reference.bibliography == *work {
        Status::Existing
    } else if prior.is_some() {
        Status::Changed
    } else {
        Status::Ambiguous
    };
    let verified = status != Status::Trashed && !inconsistent && (prior.is_some() || strong);
    Ok((status, existing, verified))
}

struct Candidate {
    status: Status,
    existing: Option<Reference>,
    verified: bool,
    merged: Option<(String, i64)>,
}

// Only the recorded input identity and the exact active trash receipt
// establish provenance. A matching DOI alone never redirects an import.
fn candidate(
    db: &Connection,
    work: &Bibliography,
    origin: &str,
    hash: &str,
    exclude: Option<i64>,
) -> Result<Candidate> {
    let (status, existing, verified) = if work.title.trim().is_empty() {
        (Status::Invalid, None, false)
    } else {
        lookup(db, work, origin, hash, exclude)?
    };
    if status == Status::Trashed
        && let Some(donor) = &existing
        && let Source::Linked(id, _) = history(db, origin, hash, exclude)?
        && id == donor.id.0
        && let Some((target, receipt)) = crate::duplicates::history::target(db, id)?
        && let Some(survivor) = read_records(db, "WHERE w.id=?1", "w.id", [target])?.pop()
    {
        let (doi, pmid) = identifiers(work);
        let (stored_doi, stored_pmid) = identifiers(&survivor.bibliography);
        let same =
            (!doi.is_empty() && doi == stored_doi) || (!pmid.is_empty() && pmid == stored_pmid);
        let verified = same
            && !contradictory(work)
            && !contradictory(&survivor.bibliography)
            && !ambiguous_ids(work, &survivor.bibliography)
            && !db
                .prepare_cached(
                    "SELECT 1 FROM search_index
                 WHERE ((doi=?1 AND doi<>'') OR (pmid=?2 AND pmid<>''))
                 AND id NOT IN (?3,?4)",
                )?
                .exists(params![doi, pmid, id, target])?;
        return Ok(Candidate {
            status: Status::Merged,
            existing: Some(survivor),
            verified,
            merged: Some((donor.citation_key.as_str().to_owned(), receipt)),
        });
    }
    Ok(Candidate {
        status,
        existing,
        verified,
        merged: None,
    })
}

// Compare only associations for the proposed match. The original PDF bytes
// are checked separately when importing, without scanning unrelated files.
fn associations(db: &Connection, existing: &Option<Reference>) -> Result<Option<String>> {
    let Some(work) = existing else {
        return Ok(None);
    };
    let state = db
        .prepare_cached(
            "SELECT json_group_array(json_array(id,role,mode,name,path,sha256,origin) ORDER BY id)
         FROM attachments WHERE work_id=?1",
        )?
        .query_row([work.id.0], |r| r.get::<_, String>(0))?;
    Ok(Some(digest(state.as_bytes())))
}

// An explicit Separate may refer to a duplicate within this very file.
// Only for that decision, ignore additions made by this batch itself.
pub(super) fn recheck(
    db: &Connection,
    row: &PreviewRow,
    exclude_additions: Option<i64>,
) -> Result<()> {
    let Candidate {
        status,
        existing,
        verified,
        merged,
    } = candidate(
        db,
        &row.record.work,
        &row.origin,
        &row.fingerprint,
        exclude_additions,
    )?;
    if row.verified && !verified
        || status != row.matched
        || merged != row.merged
        || existing != row.existing
        || associations(db, &existing)? != row.associations
    {
        return Err(CONFLICT);
    }
    Ok(())
}

impl Seen {
    // If one source ID, DOI or PMID refers to incompatible works, the first
    // row is just as uncertain as the later ones. Flag it before choosing keys.
    pub(super) fn in_file(records: &[ImportedRecord]) -> Self {
        let mut seen = Self::default();
        let mut pairs = HashMap::new();
        let mut supplied = HashSet::new();
        let mut source_ids = HashMap::new();
        for record in records {
            // An earlier generated candidate must not consume a later explicit key.
            if let Some(key) = &record.key {
                seen.requested.insert(key.clone());
            }
            let (doi, pmid) = identifiers(&record.work);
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

    pub(super) fn compare(
        &mut self,
        db: &Connection,
        record: ImportedRecord,
        format: Format,
        source: &str,
        pdfs: Vec<Option<String>>,
        template: &str,
    ) -> Result<PreviewRow> {
        let fingerprint = fingerprint(&record);
        let identity = record
            .source_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&fingerprint);
        let origin = digest(format!("{}\0{source}\0{identity}", format_name(format)).as_bytes());
        let Candidate {
            mut status,
            existing,
            verified,
            merged,
        } = candidate(db, &record.work, &origin, &fingerprint, None)?;
        let matched = status;
        let associations = associations(db, &existing)?;
        let (doi, pmid) = identifiers(&record.work);
        let conflicting = contradictory(&record.work);
        // An exact title-only match has no strong identifier but also no
        // conflicting one. Preserve its existing retry behavior.
        let conflict = status == Status::Existing
            && (conflicting
                || (!verified
                    && (!doi.is_empty()
                        || !pmid.is_empty()
                        || existing
                            .as_ref()
                            .is_some_and(|r| contradictory(&r.bibliography)))));
        let mut duplicate = !self.origins.insert(identity.to_owned())
            || (status == Status::Changed && self.repeated.contains(identity));
        let title = index::normalized(&record.work.title);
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
        let mut key_query = db.prepare_cached(
            "SELECT 1 FROM works WHERE citation_key=?1
             UNION ALL SELECT 1 FROM retired_keys WHERE citation_key=?1",
        )?;
        let key = if matches!(status, Status::Existing | Status::Changed | Status::Trashed)
            && let Some(old) = &existing
        {
            old.citation_key.as_str().to_owned()
        } else if let Some(requested) = &record.key
            && CitationKey::new(requested).is_some()
            && !self.keys.contains(requested)
            && !key_query.exists([requested])?
        {
            requested.clone()
        } else {
            if status == Status::New && record.key.is_some() {
                status = Status::KeyConflict;
            }
            let (stem, separator) = if template.is_empty() {
                (format!("ref{}", &fingerprint[..12]), '-')
            } else {
                reference_application::naming::key_parts(template, &record.work)
                    .ok_or(crate::StorageError::InvalidField("citation template"))?
            };
            let number = self.next.entry(stem.clone()).or_insert(1);
            loop {
                let candidate = reference_application::naming::candidate(&stem, separator, *number);
                *number += 1;
                if !self.requested.contains(&candidate)
                    && !self.keys.contains(&candidate)
                    && !key_query.exists([&candidate])?
                {
                    break candidate;
                }
            }
        };
        self.keys.insert(key.clone());
        Ok(PreviewRow {
            key,
            existing,
            status,
            matched,
            merged,
            conflict,
            verified: verified
                && !conflicting
                && status == matched
                && (status != Status::Merged || !self.repeated.contains(identity))
                && record.work.kind != ReferenceKind::Other,
            record,
            associations,
            missing: pdfs.iter().filter(|pdf| pdf.is_none()).count(),
            pdfs,
            origin,
            fingerprint,
        })
    }
}
