//! Select compact rows by ID without joining the abstract or all authors.
mod identity;
use reference_application::{
    ListChunk, ListIndex, ListPdf, ListRow, ListScope, ListStore, PdfFilter, SearchRequest,
    TrashEntry,
};
use reference_domain::{LabelId, Reference, ReferenceId, ReferenceKind};
use rusqlite::{Connection, OpenFlags, Transaction, params, params_from_iter};
use std::{collections::HashMap, path::Path};

use crate::{
    Result, SqliteStore, StorageError, index, labels, migration, records::read_records, search,
};

fn ordered_ids(
    tx: &Transaction<'_>,
    request: SearchRequest<'_>,
    scope: ListScope,
    pdf: PdfFilter,
    limit: i64,
) -> Result<Vec<ReferenceId>> {
    let plan = search::matched(tx, request, scope, pdf)?;
    let (sql, sort_ids) = plan.list_sql(request);
    let mut ids = tx
        .prepare(&sql)?
        .query_map(params![plan.term, plan.label_id, limit], |r| {
            Ok(ReferenceId(r.get(0)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if sort_ids {
        ids.sort_unstable_by_key(|id| id.0);
    }
    Ok(ids)
}

impl SqliteStore {
    /// Search active works on a read-only snapshot for an all-or-nothing batch.
    /// Ignore pagination offset and return `None` if more than `request.limit`
    /// match. A stale search index must be refreshed by the library first.
    pub fn read_batch_index(
        path: &Path,
        request: SearchRequest<'_>,
        label: Option<LabelId>,
        pdf: PdfFilter,
    ) -> Result<Option<ListIndex>> {
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.pragma_update(None, "trusted_schema", false)?;
        index::register_functions(&db)?;
        let tx = db.transaction()?;
        migration::check_preview(&tx)?;
        index::remember_schema(&tx)?;
        let ids = ordered_ids(
            &tx,
            request,
            ListScope::Active(label),
            pdf,
            i64::from(request.limit) + 1,
        )?;
        let result = if ids.len() > request.limit as usize {
            None
        } else {
            Some(ListIndex {
                ids,
                labels: labels::read_labels(&tx)?,
            })
        };
        tx.commit()?;
        Ok(result)
    }

    /// Read selected records from an already-open library without reserving
    /// the writer, running migrations or holding a connection during rendering.
    pub fn read_selection(path: &Path, ids: &[ReferenceId]) -> Result<Vec<Reference>> {
        Self::selection_reader(path)?.selected_references(ids)
    }

    /// Read active records for manuscript reconciliation, skipping missing or
    /// trashed IDs. For direct output use the strict `read_selection` instead.
    pub fn read_available(path: &Path, ids: &[ReferenceId]) -> Result<Vec<Reference>> {
        Self::selection_reader(path)?.available_references(ids)
    }

    /// Return a bounded page of committed changes, skipping trashed and missing works.
    pub fn import_page(&self, batch: i64, after: i64) -> Result<Vec<(i64, ReferenceId)>> {
        let mut stmt=self.db.prepare(
            "SELECT l.position,w.id FROM import_lines l JOIN works w ON w.id=l.work_id
             WHERE l.batch=?1 AND l.position>?2 AND (l.decision IN ('add','update','merge-update') OR l.attached>0 OR l.missing>0)
             AND NOT EXISTS (SELECT 1 FROM trash WHERE work_id=w.id)
             ORDER BY l.position LIMIT 32"
        )?;
        stmt.query_map((batch, after), |r| Ok((r.get(0)?, ReferenceId(r.get(1)?))))?
            .collect::<rusqlite::Result<_>>()
            .map_err(Into::into)
    }

    /// Open a current library without running startup recovery or competing for a writer.
    pub fn reader(path: &Path) -> Result<Self> {
        let db = Self::selection_reader(path)?;
        crate::migration::check_reader(&db.db)?;
        Ok(db)
    }

    fn selection_reader(path: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.pragma_update(None, "trusted_schema", false)?;
        Ok(Self { db })
    }

    /// Read complete active references from one snapshot in selection order.
    /// Repeated IDs preserve their positions. Missing or trashed IDs fail the
    /// whole request so callers never format an incomplete citation.
    pub fn selected_references(&self, ids: &[ReferenceId]) -> Result<Vec<Reference>> {
        let selected = self.available_references(ids)?;
        if selected.len() != ids.len() {
            return Err(rusqlite::Error::QueryReturnedNoRows.into());
        }
        Ok(selected)
    }

    fn available_references(&self, ids: &[ReferenceId]) -> Result<Vec<Reference>> {
        let tx = self.db.unchecked_transaction()?;
        let selected = selected_in(&tx, ids)?;
        tx.commit()?;
        Ok(selected)
    }

    /// Read complete ordered records and their change token from the same snapshot.
    pub fn versioned_selection(&self, ids: &[ReferenceId]) -> Result<(Vec<Reference>, [u8; 32])> {
        let tx = self.db.unchecked_transaction()?;
        let stamp = selection_stamp(&tx, ids)?;
        let selected = selected_in(&tx, ids)?;
        if selected.len() != ids.len() {
            return Err(rusqlite::Error::QueryReturnedNoRows.into());
        }
        tx.commit()?;
        Ok((selected, stamp))
    }

    /// Compare published inputs without loading or formatting all references.
    /// The token covers order, repeated IDs, public identity and all metadata.
    /// Missing and trashed works are errors, never a smaller valid selection.
    pub fn selection_stamp(&self, ids: &[ReferenceId]) -> Result<[u8; 32]> {
        selection_stamp(&self.db, ids)
    }
}

// Match the fields of records::read_records, including authors and arbitrary
// metadata. Data versions cannot be compared across different SQLite handles.
fn selection_stamp(db: &Connection, ids: &[ReferenceId]) -> Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    let mut stmt = db.prepare_cached(
        "SELECT json_array(
            w.id, w.citation_key, w.citation_label, hex(c.token), w.kind, w.title, w.year,
            w.container_title,w.doi,d.pmid,d.abstract_text,
            (SELECT json_group_array(json_array(family,given_name,organization) ORDER BY position)
             FROM authors WHERE work_id=w.id),
            (SELECT json_group_array(json_array(name,value,author) ORDER BY position)
             FROM work_metadata WHERE work_id=w.id))
         FROM json_each(?1) j JOIN works w ON w.id=j.value
         LEFT JOIN citation_ids c ON c.work_id=w.id
         LEFT JOIN work_details d ON d.work_id=w.id
         WHERE NOT EXISTS(SELECT 1 FROM trash WHERE work_id=w.id) ORDER BY j.key",
    )?;
    let input = serde_json::to_string(&ids.iter().map(|id| id.0).collect::<Vec<_>>())
        .map_err(|_| StorageError::InvalidField("selection"))?;
    let mut rows = stmt.query([input])?;
    let mut hash = Sha256::new();
    for _ in ids {
        let data: String = rows
            .next()?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)?
            .get(0)?;
        hash.update((data.len() as u64).to_be_bytes());
        hash.update(data.as_bytes());
    }
    if rows.next()?.is_some() {
        return Err(StorageError::InvalidField("selection"));
    }
    Ok(hash.finalize().into())
}

fn selected_in(tx: &Transaction<'_>, ids: &[ReferenceId]) -> Result<Vec<Reference>> {
    let mut selected = Vec::with_capacity(ids.len());
    for page in ids.chunks(500) {
        let slots = std::iter::repeat_n("?", page.len())
            .collect::<Vec<_>>()
            .join(",");
        let records = read_records(
            tx,
            &format!(
                "WHERE w.id IN ({slots}) AND NOT EXISTS (SELECT 1 FROM trash WHERE work_id=w.id)"
            ),
            "w.id",
            params_from_iter(page.iter().map(|id| id.0)),
        )?;
        let repeated = records.len() != page.len();
        let mut by_id: HashMap<_, _> = records.into_iter().map(|r| (r.id, r)).collect();
        for id in page {
            let record = if repeated {
                by_id.get(id).cloned()
            } else {
                by_id.remove(id)
            };
            selected.extend(record);
        }
    }
    Ok(selected)
}

impl ListStore for SqliteStore {
    type Error = StorageError;

    fn filtered_list_index(
        &mut self,
        request: SearchRequest<'_>,
        scope: ListScope,
        pdf: PdfFilter,
    ) -> Result<ListIndex> {
        let tx = self.db.transaction()?;
        let ids = ordered_ids(&tx, request, scope, pdf, -1)?;
        let labels = labels::read_labels(&tx)?;
        tx.commit()?;
        Ok(ListIndex { ids, labels })
    }

    fn versioned_rows(&mut self, ids: &[ReferenceId], trash: bool) -> Result<ListChunk> {
        let tx = self.db.transaction()?;
        let external = tx.pragma_query_value(None, "data_version", |row| row.get(0))?;
        let revision = (external, tx.total_changes());
        let pdf = crate::sort_keys::PDF;
        // A bounded JSON array keeps one cached statement shape for every
        // viewport size. The outer index preserves caller order and repeats.
        let mut rows = tx.prepare_cached(&format!(
            "SELECT w.citation_key, w.kind, w.title, coalesce(w.year || '', ''),
                coalesce(a.organization, trim(a.family || ' ' || a.given_name), ''),
                coalesce(w.container_title,''),coalesce(w.doi,''),coalesce(d.pmid,''),t.id,
                coalesce({pdf},0),
                coalesce((SELECT value FROM work_metadata WHERE work_id=w.id
                          AND author IS NULL AND name='volume' ORDER BY position LIMIT 1),''),
                coalesce((SELECT value FROM work_metadata WHERE work_id=w.id
                          AND author IS NULL AND name='issue' ORDER BY position LIMIT 1),''),
                coalesce((SELECT value FROM work_metadata WHERE work_id=w.id
                          AND author IS NULL AND name='pages' ORDER BY position LIMIT 1),''),
                (SELECT json_group_array(label_id ORDER BY label_id)
                  FROM work_labels WHERE work_id=w.id), w.id
             FROM json_each(?1) requested CROSS JOIN works w ON w.id=requested.value
             LEFT JOIN work_details d ON d.work_id=w.id
             LEFT JOIN authors a ON a.work_id=w.id AND a.position=0
             LEFT JOIN trash t ON t.work_id=w.id
             WHERE (t.id IS NOT NULL)=?2 ORDER BY requested.key",
        ))?;
        let mut result = Vec::with_capacity(ids.len());
        for page in ids.chunks(500) {
            let input = serde_json::to_string(&page.iter().map(|id| id.0).collect::<Vec<_>>())
                .map_err(|_| StorageError::InvalidField("viewport ids"))?;
            let mut selected = rows.query(params![input, trash])?;
            for &id in page {
                let row = selected
                    .next()?
                    .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
                if row.get::<_, i64>(14)? != id.0 {
                    return Err(rusqlite::Error::QueryReturnedNoRows.into());
                }
                let labels = serde_json::from_str::<Vec<i64>>(&row.get::<_, String>(13)?)
                    .map_err(|_| StorageError::InvalidField("viewport labels"))?
                    .into_iter()
                    .map(LabelId)
                    .collect();
                let kind = ReferenceKind::from_code(&row.get::<_, String>(1)?)
                    .ok_or(StorageError::InvalidField("kind"))?;
                result.push(ListRow {
                    id,
                    key: row.get(0)?,
                    kind,
                    title: row.get(2)?,
                    year: row.get(3)?,
                    author: row.get(4)?,
                    container: row.get(5)?,
                    doi: row.get(6)?,
                    pmid: row.get(7)?,
                    labels,
                    trash: row.get::<_, Option<i64>>(8)?.map(|entry| TrashEntry {
                        work_id: id,
                        id: entry,
                    }),
                    pdf: match row.get::<_, i32>(9)? {
                        4 => ListPdf::Main,
                        3 => ListPdf::Supplement,
                        2 => ListPdf::Other,
                        1 => ListPdf::Unresolved,
                        _ => ListPdf::None,
                    },
                    volume: row.get(10)?,
                    issue: row.get(11)?,
                    pages: row.get(12)?,
                });
            }
        }
        Ok(ListChunk {
            rows: result,
            revision,
        })
    }

    fn list_keys(&mut self, ids: &[ReferenceId]) -> Result<Vec<String>> {
        let tx = self.db.transaction()?;
        // Retired tokens outlive deleted works. Require an active work for
        // every requested ID, including repeats, before exposing any keys.
        let mut keys = tx.prepare(
            "SELECT c.token FROM works w JOIN citation_ids c ON c.work_id=w.id
             WHERE w.id=?1 AND NOT EXISTS (SELECT 1 FROM trash WHERE work_id=?1)",
        )?;
        ids.iter()
            .map(|id| {
                let token = keys.query_row([id.0], |r| r.get(0))?;
                Ok(reference_domain::citation_id(token))
            })
            .collect()
    }

    fn detail(&mut self, id: ReferenceId) -> Result<Option<Reference>> {
        let tx = self.db.transaction()?;
        Ok(read_records(
            &tx,
            "WHERE w.id=?1 AND NOT EXISTS (SELECT 1 FROM trash WHERE work_id=?1)",
            "w.id",
            [id.0],
        )?
        .pop())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn viewport_scroll_reuses_batched_queries() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = SqliteStore::open(dir.path().join("library.sqlite"))?;
        store.db.execute_batch(
            "WITH RECURSIVE seq(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM seq WHERE i<200)
             INSERT INTO works (id,citation_key,kind,title)
             SELECT i,'key'||i,'report','Sample '||i FROM seq",
        )?;
        let count = Arc::new(AtomicUsize::new(0));
        let observe = Arc::clone(&count);
        store.db.trace_v2(
            TraceEventCodes::SQLITE_TRACE_STMT,
            Some(move |event: TraceEvent<'_>| {
                if let TraceEvent::Stmt(_, sql) = event
                    && (sql.trim_start().starts_with("SELECT")
                        || sql.trim_start().starts_with("WITH"))
                {
                    observe.fetch_add(1, Ordering::Relaxed);
                }
            }),
        )?;
        let mut rows = 0;
        let mut elapsed = std::time::Duration::ZERO;
        let mut window = reference_application::ListWindow::default();
        let ids: Vec<_> = (1..=200).rev().map(ReferenceId).collect();
        for range in [0..150, 50..200, 0..150] {
            let missing = window.missing(&ids, range.clone());
            let start = std::time::Instant::now();
            let page = store.versioned_rows(&ids[missing], false)?;
            elapsed += start.elapsed();
            rows += page.rows.len();
            assert!(window.merge(&ids, range.clone(), page));
            assert!(
                window
                    .rows()
                    .iter()
                    .map(|row| row.id)
                    .eq(ids[range].iter().copied())
            );
        }
        let statements = count.load(Ordering::Relaxed);
        let db_ms = elapsed.as_secs_f64() * 1e3;
        println!("\nPERF_Q02 {{\"rows\":{rows},\"statements\":{statements},\"db_ms\":{db_ms}}}");
        assert_eq!((rows, statements), (250, 3));
        let other = Connection::open(dir.path().join("library.sqlite"))?;
        other.execute("UPDATE works SET title='Changed' WHERE id=100", [])?;
        let page = store.versioned_rows(&ids[150..200], false)?;
        assert!(!window.merge(&ids, 50..200, page));
        assert!(window.rows().is_empty());
        let page = store.versioned_rows(&ids[50..200], false)?;
        assert!(window.merge(&ids, 50..200, page));
        assert_eq!(window.rows()[50].title, "Changed");
        store
            .db
            .execute("UPDATE works SET title='Local' WHERE id=100", [])?;
        let page = store.versioned_rows(&ids[..50], false)?;
        assert!(!window.merge(&ids, 0..150, page));
        let id = ReferenceId(88);
        let repeated = store.list_rows(&[id, id], false)?;
        assert_eq!(repeated[0].id, repeated[1].id);
        assert!(store.list_rows(&[id, ReferenceId(300)], false).is_err());
        Ok(())
    }
}
