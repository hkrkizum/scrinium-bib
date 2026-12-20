//! Select compact rows by ID without joining the abstract or all authors.
use reference_application::{ListIndex, ListRow, ListScope, ListStore, SearchRequest, TrashEntry};
use reference_domain::{LabelId, Reference, ReferenceId};
use rusqlite::params;

use crate::{Result, SqliteStore, labels, read_records, search};

impl ListStore for SqliteStore {
    fn list_index(&mut self, request: SearchRequest<'_>, scope: ListScope) -> Result<ListIndex> {
        let tx = self.db.transaction()?;
        let plan = search::matched(&tx, request, scope)?;
        let ordered = search::ordered_ids(&plan.matches, request.sort);
        let ids = tx
            .prepare(&format!("{ordered} ORDER BY {}", plan.order))?
            .query_map(params![plan.term, plan.label_id], |r| {
                Ok(ReferenceId(r.get(0)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let labels = labels::read_labels(&tx)?;
        tx.commit()?;
        Ok(ListIndex { ids, labels })
    }

    fn list_rows(&mut self, ids: &[ReferenceId], trash: bool) -> Result<Vec<ListRow>> {
        let tx = self.db.transaction()?;
        let mut rows = tx.prepare(
            "SELECT w.citation_key, w.kind, w.title, coalesce(w.year || '', ''),
                coalesce(a.organization, trim(a.family || ' ' || a.given_name), ''),
                coalesce(w.container_title,''),coalesce(w.doi,''),coalesce(d.pmid,''),t.id
             FROM works w LEFT JOIN work_details d ON d.work_id=w.id
             LEFT JOIN authors a ON a.work_id=w.id AND a.position=0
             LEFT JOIN trash t ON t.work_id=w.id
             WHERE w.id=?1 AND (t.id IS NOT NULL)=?2",
        )?;
        let mut links =
            tx.prepare("SELECT label_id FROM work_labels WHERE work_id=?1 ORDER BY label_id")?;
        ids.iter()
            .map(|&id| {
                let labels = links
                    .query_map([id.0], |r| Ok(LabelId(r.get(0)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                Ok(rows.query_row(params![id.0, trash], |row| {
                    Ok(ListRow {
                        id,
                        key: row.get(0)?,
                        kind: row.get(1)?,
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
                    })
                })?)
            })
            .collect()
    }

    fn list_keys(&mut self, ids: &[ReferenceId]) -> Result<Vec<String>> {
        let tx = self.db.transaction()?;
        let mut keys=tx.prepare("SELECT citation_key FROM works WHERE id=?1 AND NOT EXISTS (SELECT 1 FROM trash WHERE work_id=?1)")?;
        ids.iter()
            .map(|id| Ok(keys.query_row([id.0], |r| r.get(0))?))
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
