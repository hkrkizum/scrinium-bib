//! Select compact rows by ID without joining the abstract or all authors.
mod identity;
use reference_application::{
    ListIndex, ListPdf, ListRow, ListScope, ListStore, PdfFilter, SearchRequest, TrashEntry,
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
             WHERE l.batch=?1 AND l.position>?2 AND (l.decision IN ('add','update','merge-update') OR l.attached>0)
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
        let mut selected = Vec::with_capacity(ids.len());
        for page in ids.chunks(500) {
            let slots = std::iter::repeat_n("?", page.len())
                .collect::<Vec<_>>()
                .join(",");
            let records = read_records(
                &tx,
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
        tx.commit()?;
        Ok(selected)
    }
}

impl ListStore for SqliteStore {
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

    fn list_rows(&mut self, ids: &[ReferenceId], trash: bool) -> Result<Vec<ListRow>> {
        let tx = self.db.transaction()?;
        let pdf = crate::sort_keys::PDF;
        let mut rows = tx.prepare(&format!(
            "SELECT w.citation_key, w.kind, w.title, coalesce(w.year || '', ''),
                coalesce(a.organization, trim(a.family || ' ' || a.given_name), ''),
                coalesce(w.container_title,''),coalesce(w.doi,''),coalesce(d.pmid,''),t.id,
                coalesce({pdf},0),
                coalesce((SELECT value FROM work_metadata WHERE work_id=w.id
                          AND author IS NULL AND name='volume' ORDER BY position LIMIT 1),''),
                coalesce((SELECT value FROM work_metadata WHERE work_id=w.id
                          AND author IS NULL AND name='issue' ORDER BY position LIMIT 1),''),
                coalesce((SELECT value FROM work_metadata WHERE work_id=w.id
                          AND author IS NULL AND name='pages' ORDER BY position LIMIT 1),'')
             FROM works w LEFT JOIN work_details d ON d.work_id=w.id
             LEFT JOIN authors a ON a.work_id=w.id AND a.position=0
             LEFT JOIN trash t ON t.work_id=w.id
             WHERE w.id=?1 AND (t.id IS NOT NULL)=?2",
        ))?;
        let mut links =
            tx.prepare("SELECT label_id FROM work_labels WHERE work_id=?1 ORDER BY label_id")?;
        ids.iter()
            .map(|&id| {
                let labels = links
                    .query_map([id.0], |r| Ok(LabelId(r.get(0)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                let mut selected = rows.query(params![id.0, trash])?;
                let row = selected
                    .next()?
                    .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
                let kind = ReferenceKind::from_code(&row.get::<_, String>(1)?)
                    .ok_or(StorageError::InvalidField("kind"))?;
                Ok(ListRow {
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
                })
            })
            .collect()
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
