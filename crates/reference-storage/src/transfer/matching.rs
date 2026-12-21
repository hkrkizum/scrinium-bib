use super::{CONFLICT, PreviewRow, Status, digest, format_name};
use crate::{Result, index, read_records};
use reference_domain::{Bibliography, CitationKey, Reference, ReferenceKind};
use reference_import::{Format, ImportedRecord};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Seen {
    origins: HashSet<String>,
    keys: HashSet<String>,
    requested: HashSet<String>,
    next: HashMap<String, u64>,
    identities: HashSet<String>,
}

fn identifiers(work: &Bibliography) -> (String, String) {
    (
        index::doi(work.doi.as_deref().unwrap_or_default()),
        index::trimmed(work.pmid.as_deref().unwrap_or_default()),
    )
}

fn ambiguous_ids(work: &Bibliography, other: &Bibliography) -> bool {
    let (a, b) = identifiers(work);
    let (c, d) = identifiers(other);
    (!a.is_empty() && !c.is_empty() && a != c) || (!b.is_empty() && !d.is_empty() && b != d)
}

fn lookup(
    db: &Connection,
    work: &Bibliography,
    origin: &str,
    hash: &str,
    exclude_additions: Option<i64>,
) -> Result<(Status, Option<Reference>)> {
    let link: Option<(Option<i64>, String)> = db
        .prepare_cached(
            "SELECT work_id,fingerprint FROM import_lines
         WHERE origin=?1 AND decision IN ('add','update','keep') AND batch IS NOT ?2
         ORDER BY batch DESC,position DESC LIMIT 1",
        )?
        .query_row(params![origin, exclude_additions], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?;
    if matches!(link, Some((None, _))) {
        return Ok((Status::Trashed, None));
    }
    let (doi, pmid) = identifiers(work);
    let mut ids = db
        .prepare_cached(
            "SELECT id FROM (
                SELECT id FROM search_index WHERE doi=?1 AND doi<>''
                UNION SELECT id FROM search_index WHERE pmid=?2 AND pmid<>''
             ) AS hit WHERE ?3 IS NULL OR NOT EXISTS (
                SELECT 1 FROM import_lines WHERE batch=?3 AND work_id=hit.id AND decision='add'
             ) LIMIT 2",
        )?
        .query_map(params![doi, pmid, exclude_additions], |row| {
            row.get::<_, i64>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let (id, prior) = if let Some((Some(id), fingerprint)) = link {
        (id, Some(fingerprint))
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
            return Ok((Status::New, None));
        };
        (id, None)
    };
    let existing = read_records(db, "WHERE w.id=?1", "w.id", [id])?.pop();
    let Some(reference) = &existing else {
        return Ok((Status::Trashed, None));
    };
    let status = if db
        .prepare_cached("SELECT 1 FROM trash WHERE work_id=?1")?
        .exists([id])?
    {
        Status::Trashed
    } else if prior.as_deref() == Some(hash) {
        Status::Existing
    } else if ids.iter().any(|&other| other != id) || ambiguous_ids(work, &reference.bibliography) {
        Status::Ambiguous
    } else if reference.bibliography == *work {
        Status::Existing
    } else if prior.is_some() {
        Status::Changed
    } else {
        Status::Ambiguous
    };
    Ok((status, existing))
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
pub(super) fn recheck(db: &Connection, row: &PreviewRow, batch: i64) -> Result<()> {
    let (status, existing) = lookup(
        db,
        &row.record.work,
        &row.origin,
        &row.fingerprint,
        (row.status == Status::Ambiguous).then_some(batch),
    )?;
    if status != row.matched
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
        let mut source_ids = HashMap::new();
        for record in records {
            // An earlier generated candidate must not consume a later explicit key.
            if let Some(key) = &record.key {
                seen.requested.insert(key.clone());
            }
            let (doi, pmid) = identifiers(&record.work);
            if let Some(id) = record.source_id.as_deref() {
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
        missing: usize,
        template: &str,
    ) -> Result<PreviewRow> {
        let fingerprint = digest(record.raw.as_bytes());
        let identity = record
            .source_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&fingerprint);
        let origin = digest(format!("{}\0{source}\0{identity}", format_name(format)).as_bytes());
        let (mut status, existing) = if record.work.title.trim().is_empty() {
            (Status::Invalid, None)
        } else {
            lookup(db, &record.work, &origin, &fingerprint, None)?
        };
        let matched = status;
        let associations = associations(db, &existing)?;
        let (doi, pmid) = identifiers(&record.work);
        let conflicting = record
            .work
            .metadata
            .iter()
            .any(|field| match field.name.as_str() {
                "doi" => index::doi(&field.value) != doi,
                "pmid" => index::trimmed(&field.value) != pmid,
                _ => false,
            });
        let mut duplicate = !self.origins.insert(identity.to_owned());
        for (k, value) in [
            ("doi", doi),
            ("pmid", pmid),
            (
                "title",
                format!(
                    "{}:{:?}",
                    index::normalized(&record.work.title),
                    record.work.year
                ),
            ),
        ] {
            if !value.is_empty() && !self.identities.insert(format!("{k}:{value}")) {
                duplicate = true;
            }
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
            let stem = if template.is_empty() {
                format!("ref{}", &fingerprint[..12])
            } else {
                crate::naming::key_stem(template, &record.work)
                    .ok_or(crate::StorageError::InvalidField("citation template"))?
            };
            let number = self.next.entry(stem.clone()).or_insert(1);
            loop {
                let candidate = crate::naming::candidate(&stem, *number);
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
            record,
            key,
            existing,
            status,
            matched,
            associations,
            missing,
            origin,
            fingerprint,
        })
    }
}
