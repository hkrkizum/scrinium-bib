//! SQLite reference reads and atomic registration and editing.
use crate::{Result, SqliteStore, StorageError, index, metadata, migration::check_schema};
use reference_application::{EditOutcome, ReferenceEditor, ReferenceReader, ReferenceRegistration};
use reference_domain::{Author, Bibliography, CitationKey, Reference, ReferenceId, ReferenceKind};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

impl ReferenceRegistration for SqliteStore {
    type Error = StorageError;

    fn insert_reference(
        &mut self,
        key: &CitationKey,
        work: &Bibliography,
    ) -> Result<Option<ReferenceId>> {
        let tx = crate::writers::foreground(&mut self.db)?;
        check_schema(&tx, false)?;
        let result = insert_in(&tx, key, work)?;
        tx.commit()?;
        Ok(result)
    }
}

impl ReferenceReader for SqliteStore {
    type Error = StorageError;

    fn active_references(&self) -> Result<Vec<Reference>> {
        // Keep authors and extended fields on the same snapshot.
        let tx = self.db.unchecked_transaction()?;
        let records = read_records(
            &tx,
            "WHERE NOT EXISTS (SELECT 1 FROM trash WHERE work_id = w.id)",
            "w.id",
            [],
        )?;
        tx.commit()?;
        Ok(records)
    }
}

impl ReferenceEditor for SqliteStore {
    type Error = StorageError;

    fn replace(
        &mut self,
        original: &Reference,
        work: &Bibliography,
        label: &str,
    ) -> Result<EditOutcome> {
        // Reserve the writer before comparing, including the ordered authors.
        let tx = crate::writers::foreground(&mut self.db)?;
        check_schema(&tx, false)?;
        let result = replace_in(&tx, original, work)?;
        if matches!(result, EditOutcome::Updated) && label != original.citation_key.label() {
            if !reference_domain::valid_citation_label(label) {
                return Err(StorageError::InvalidField("citation label"));
            }
            tx.execute(
                "UPDATE works SET citation_label=NULLIF(?1, citation_key) WHERE id=?2",
                params![label, original.id.0],
            )?;
        }
        tx.commit()?;
        Ok(result)
    }
}

pub(super) fn read_records(
    db: &Connection,
    filter: &str,
    order: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<Reference>> {
    let mut query = db.prepare(&format!(
        "SELECT w.id, w.citation_key, w.citation_label, c.token AS public_token, w.kind, w.title, w.year, w.container_title, w.doi,
                d.pmid, d.abstract_text,
                a.position, a.family, a.given_name, a.organization
         FROM works w LEFT JOIN citation_ids c ON c.work_id = w.id LEFT JOIN work_details d ON d.work_id = w.id
         LEFT JOIN authors a ON a.work_id = w.id
         {filter} ORDER BY {order}, a.position"
    ))?;
    let mut rows = query.query(params)?;
    let mut records: Vec<Reference> = Vec::new();
    while let Some(row) = rows.next()? {
        let id = ReferenceId(row.get("id")?);
        let record = match records.last_mut() {
            Some(last) if last.id == id => last,
            _ => records.push_mut(read_reference(id, row)?),
        };
        if row.get::<_, Option<i64>>("position")?.is_some() {
            let author = match row.get("organization")? {
                Some(name) => Author::Organization(name),
                None => Author::Person {
                    family: row.get("family")?,
                    given: row.get("given_name")?,
                },
            };
            record.bibliography.authors.push(author);
        }
    }
    metadata::read(db, &mut records)?;
    Ok(records)
}

fn read_reference(id: ReferenceId, row: &Row<'_>) -> Result<Reference> {
    let code = row
        .get_ref("kind")?
        .as_str()
        .map_err(|_| StorageError::InvalidField("kind"))?;
    let kind = ReferenceKind::from_code(code).ok_or(StorageError::InvalidField("kind"))?;
    Ok(Reference {
        id,
        citation_key: CitationKey::new(row.get::<_, String>("citation_key")?)
            .ok_or(StorageError::InvalidField("citation_key"))?
            .with_token(row.get("public_token")?)
            .with_label(row.get("citation_label")?),
        bibliography: Bibliography {
            kind,
            title: row.get("title")?,
            year: row.get("year")?,
            container_title: row.get("container_title")?,
            doi: row.get("doi")?,
            pmid: row.get("pmid")?,
            abstract_text: row.get("abstract_text")?,
            authors: Vec::new(),
            metadata: Vec::new(),
        },
    })
}

fn save_details(tx: &Transaction<'_>, id: i64, work: &Bibliography) -> Result<()> {
    if work.pmid.is_none() && work.abstract_text.is_none() {
        tx.execute("DELETE FROM work_details WHERE work_id = ?1", [id])?;
    } else {
        tx.execute(
            "INSERT INTO work_details (work_id, pmid, abstract_text) VALUES (?1, ?2, ?3)
             ON CONFLICT(work_id) DO UPDATE SET
                 pmid = excluded.pmid, abstract_text = excluded.abstract_text",
            params![id, work.pmid, work.abstract_text],
        )?;
    }
    Ok(())
}

fn insert_authors(tx: &Transaction<'_>, id: i64, authors: &[Author]) -> Result<()> {
    let mut insert = tx.prepare(
        "INSERT INTO authors (work_id, position, family, given_name, organization)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (position, author) in (0_i64..).zip(authors) {
        let (family, given, group) = match author {
            Author::Person { family, given } => (Some(family), Some(given), None),
            Author::Organization(name) => (None, None, Some(name)),
        };
        insert.execute(params![id, position, family, given, group])?;
    }
    Ok(())
}

// Import provenance and the corresponding write share a single commit.
pub(super) fn insert_in(
    tx: &Transaction<'_>,
    key: &CitationKey,
    work: &Bibliography,
) -> Result<Option<ReferenceId>> {
    if !work.has_title() {
        return Err(StorageError::InvalidField("title"));
    }
    let id = tx
        .query_row(
            "INSERT INTO works (citation_key, kind, title, year, container_title, doi, citation_label)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, NULLIF(?7,?1)
                 WHERE NOT EXISTS (SELECT 1 FROM retired_keys WHERE citation_key = ?1)
                 ON CONFLICT(citation_key) DO NOTHING RETURNING id",
            params![
                key.as_str(),
                work.kind.as_str(),
                work.title,
                work.year,
                work.container_title,
                work.doi, key.label()
            ],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    let Some(id) = id else {
        return Ok(None);
    };
    insert_authors(tx, id, &work.authors)?;
    metadata::insert(tx, id, &work.metadata)?;
    if work.pmid.is_some() || work.abstract_text.is_some() {
        save_details(tx, id, work)?;
    }
    index::flush(tx)?;

    Ok(Some(ReferenceId(id)))
}

pub(super) fn replace_in(
    tx: &Transaction<'_>,
    original: &Reference,
    work: &Bibliography,
) -> Result<EditOutcome> {
    if !work.has_title() {
        return Err(StorageError::InvalidField("title"));
    }
    let id = original.id.0;
    let current = read_records(
        tx,
        "WHERE w.id = ?1 AND NOT EXISTS (SELECT 1 FROM trash WHERE work_id = w.id)",
        "w.id",
        [id],
    )?;
    let Some(saved) = current.first() else {
        return Ok(EditOutcome::NotFound);
    };
    if saved != original {
        return Ok(EditOutcome::Conflict);
    }
    // Keep the revision check even for a label-only edit. Updating any
    // bibliographic column triggers a rebuild of this work's search data.
    if work == &saved.bibliography {
        return Ok(EditOutcome::Updated);
    }
    tx.execute(
        "UPDATE works SET kind = ?2, title = ?3, year = ?4, container_title = ?5, doi = ?6
             WHERE id = ?1",
        params![
            id,
            work.kind.as_str(),
            work.title,
            work.year,
            work.container_title,
            work.doi
        ],
    )?;
    if work.authors != original.bibliography.authors {
        tx.execute("DELETE FROM authors WHERE work_id = ?1", [id])?;
        insert_authors(tx, id, &work.authors)?;
    }
    if work.metadata != original.bibliography.metadata {
        tx.execute("DELETE FROM work_metadata WHERE work_id = ?1", [id])?;
        metadata::insert(tx, id, &work.metadata)?;
    }
    if work.pmid != original.bibliography.pmid
        || work.abstract_text != original.bibliography.abstract_text
    {
        save_details(tx, id, work)?;
    }
    index::flush(tx)?;

    Ok(EditOutcome::Updated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_only_changes_do_not_write_the_search_index() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = SqliteStore::open(dir.path().join("library.sqlite"))?;
        store.db.execute_batch(
            "INSERT INTO works (citation_key,kind,title) VALUES ('sample','report','Sample')",
        )?;
        let original = store.active_references()?.remove(0);
        let before = store.db.total_changes();
        store.replace(&original, &original.bibliography, "label")?;
        assert_eq!(store.db.total_changes() - before, 1);
        assert_eq!(store.active_references()?[0].citation_key.label(), "label");
        assert!(matches!(
            store.replace(&original, &original.bibliography, "stale")?,
            EditOutcome::Conflict
        ));
        Ok(())
    }
}
