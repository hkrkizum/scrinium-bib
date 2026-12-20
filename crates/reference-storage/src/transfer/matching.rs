use super::{PreviewRow, Status, attachment_path, digest, format_name};
use crate::{Result, attachments, index, read_records};
use reference_domain::{Bibliography, CitationKey, Reference, ReferenceKind};
use reference_import::{Format, ImportedRecord};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

#[derive(Default)]
pub(super) struct Seen {
    origins: HashSet<String>,
    keys: HashSet<String>,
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
) -> Result<(Status, Option<Reference>)> {
    let link:Option<(Option<i64>,String)>=db.query_row(
        "SELECT work_id,fingerprint FROM import_lines WHERE origin=?1 AND decision IN ('add','update','keep')
         ORDER BY batch DESC,position DESC LIMIT 1",[origin],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    if matches!(link, Some((None, _))) {
        return Ok((Status::Trashed, None));
    }
    let (doi, pmid) = identifiers(work);
    let mut ids = db
        .prepare_cached(
            "SELECT id FROM search_index WHERE doi=?1 AND doi<>''
            UNION SELECT id FROM search_index WHERE pmid=?2 AND pmid<>'' LIMIT 2",
        )?
        .query_map(params![doi, pmid], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let (id, prior) = if let Some((Some(id), fingerprint)) = link {
        (id, Some(fingerprint))
    } else {
        if ids.is_empty() {
            ids=db.prepare_cached("SELECT w.id FROM works w WHERE w.id IN
              (SELECT id FROM search_index WHERE title=?1) AND (w.year IS ?2 OR w.year IS NULL OR ?2 IS NULL) LIMIT 2")?
              .query_map(params![index::normalized(&work.title),work.year],|r|r.get(0))?
              .collect::<rusqlite::Result<Vec<_>>>()?;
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

impl Seen {
    // If one source ID, DOI or PMID refers to incompatible works, the first
    // row is just as uncertain as the later ones. Flag it before choosing keys.
    pub(super) fn in_file(records: &[ImportedRecord]) -> Self {
        let mut seen = Self::default();
        let mut pairs = HashMap::new();
        let mut source_ids = HashMap::new();
        for record in records {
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
        root: Option<&Path>,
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
            lookup(db, &record.work, &origin, &fingerprint)?
        };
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
        let auto = format!("ref{}", &fingerprint[..12]);
        let mut key = record.key.clone().unwrap_or_else(|| auto.clone());
        let mut key_query=db.prepare_cached("SELECT 1 FROM works WHERE citation_key=?1 UNION ALL SELECT 1 FROM retired_keys WHERE citation_key=?1")?;
        let mut suffix = 0;
        while CitationKey::new(key.as_str()).is_none()
            || self.keys.contains(&key)
            || key_query.exists([&key])?
        {
            if status == Status::New && record.key.is_some() {
                status = Status::KeyConflict;
            }
            suffix += 1;
            key = format!("{auto}-{suffix}");
        }
        if matches!(status, Status::Existing | Status::Changed | Status::Trashed)
            && let Some(old) = &existing
        {
            key = old.citation_key.as_str().to_owned()
        }
        self.keys.insert(key.clone());
        let missing = record
            .attachments
            .iter()
            .filter(|v| {
                root.zip(attachment_path(v))
                    .and_then(|(base, relative)| attachments::relative_source(base, &relative).ok())
                    .is_none_or(|(_, p)| !p.is_file())
            })
            .count();
        Ok(PreviewRow {
            record,
            key,
            existing,
            status,
            missing,
            origin,
            fingerprint,
        })
    }
}
