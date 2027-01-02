use reference_application::{Cleanup, TrashEntry, TrashError, TrashStore};
use reference_domain::ReferenceId;
use rusqlite::Transaction;
use std::collections::HashSet;

use crate::{SqliteStore, StorageError, migration::check_schema};

type WriteResult = Result<(), TrashError<StorageError>>;

fn storage(error: impl Into<StorageError>) -> TrashError<StorageError> {
    TrashError::Storage(error.into())
}

impl SqliteStore {
    fn issued_here(&self, entries: &[TrashEntry]) -> bool {
        !entries.is_empty()
            && entries.iter().all(|entry| self.trash.owns(*entry))
            && self.file.matches(&self.db)
    }

    // Read the entire selection in one snapshot before any backup hook.
    // Release it before backup; remove_receipts rechecks under the writer.
    fn current_receipts(&self, entries: &[TrashEntry]) -> rusqlite::Result<bool> {
        let tx = self.db.unchecked_transaction()?;
        {
            let mut seen = HashSet::with_capacity(entries.len());
            let mut lookup = tx.prepare("SELECT 1 FROM trash WHERE id=?1 AND work_id=?2")?;
            for entry in entries {
                if !seen.insert(entry.id()) || !lookup.exists([entry.id(), entry.work_id().0])? {
                    return Ok(false);
                }
            }
        }
        tx.commit()?;
        Ok(self.file.matches(&self.db))
    }

    fn write_trash(
        &mut self,
        change: impl FnOnce(&Transaction<'_>) -> crate::Result<bool>,
    ) -> WriteResult {
        let tx = crate::writers::foreground(&mut self.db).map_err(storage)?;
        check_schema(&tx, false).map_err(storage)?;
        if !self.file.matches(&tx) || !change(&tx).map_err(storage)? || !self.file.matches(&tx) {
            tx.rollback().map_err(storage)?;
            return Err(TrashError::Conflict);
        }
        tx.commit().map_err(storage)
    }
}

// Match both identities so an old confirmation cannot affect a later move.
fn remove_receipts(tx: &Transaction<'_>, entries: &[TrashEntry]) -> rusqlite::Result<bool> {
    let mut delete = tx.prepare("DELETE FROM trash WHERE id = ?1 AND work_id = ?2")?;
    for entry in entries {
        if delete.execute([entry.id(), entry.work_id().0])? != 1 {
            return Ok(false);
        }
    }
    Ok(true)
}

impl TrashStore for SqliteStore {
    type Error = StorageError;

    fn move_to_trash(&mut self, ids: &[ReferenceId]) -> WriteResult {
        self.write_trash(|tx| {
            let mut insert = tx.prepare(
                "INSERT INTO trash (work_id) SELECT id FROM works WHERE id = ?1
                 ON CONFLICT(work_id) DO NOTHING",
            )?;
            for id in ids {
                if insert.execute([id.0])? != 1 {
                    return Ok(false);
                }
            }
            Ok(true)
        })
    }

    fn trash_entry(&self, work: ReferenceId) -> crate::Result<TrashEntry> {
        let receipt =
            self.db
                .query_row("SELECT id FROM trash WHERE work_id=?1", [work.0], |row| {
                    row.get(0)
                })?;
        Ok(self.trash.issue(work, receipt))
    }

    fn owns_trash(&self, entries: &[TrashEntry]) -> bool {
        self.issued_here(entries) && matches!(self.current_receipts(entries), Ok(true))
    }

    fn restore(&mut self, entries: &[TrashEntry]) -> WriteResult {
        if !self.issued_here(entries) {
            return Err(TrashError::Conflict);
        }
        self.write_trash(|tx| Ok(remove_receipts(tx, entries)?))
    }

    fn delete_permanently(
        &mut self,
        entries: &[TrashEntry],
    ) -> Result<Cleanup, TrashError<StorageError>> {
        if !self.issued_here(entries) {
            return Err(TrashError::Conflict);
        }
        self.write_trash(|tx| {
            if !remove_receipts(tx, entries)? {
                return Ok(false);
            }
            let mut retire = tx.prepare(
                "INSERT INTO retired_keys (citation_key)
                 SELECT citation_key FROM works WHERE id = ?1",
            )?;
            let mut links = tx.prepare("DELETE FROM work_labels WHERE work_id = ?1")?;
            let mut authors = tx.prepare("DELETE FROM authors WHERE work_id = ?1")?;
            let mut works = tx.prepare("DELETE FROM works WHERE id = ?1")?;
            for entry in entries {
                let id = [entry.work_id().0];
                crate::attachments::queue_work(tx, entry.work_id().0)?;
                if retire.execute(id)? != 1 {
                    return Ok(false);
                }
                links.execute(id)?;
                authors.execute(id)?;
                if works.execute(id)? != 1 {
                    return Ok(false);
                }
            }
            crate::index::flush(tx)?;
            Ok(true)
        })?;
        Ok(self.cleanup_attachments())
    }
}

#[cfg(test)]
mod tests {
    use reference_application::{IndexMaintenance, TrashStore};
    use reference_domain::ReferenceId;

    use crate::SqliteStore;

    #[test]
    fn purge_clears_selected_rows_from_the_live_search_index()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let mut store = SqliteStore::open(dir.path().join("library.sqlite"))?;
        store.db.execute_batch(
            "INSERT INTO works (id, citation_key, kind, title) VALUES
             (1, 'a', 'report', 'First'), (2, 'b', 'report', 'Second'), (3, 'c', 'report', 'Third')",
        )?;
        store.rebuild_search_index()?;
        store.move_to_trash(&[ReferenceId(1), ReferenceId(3)])?;
        let entries = [
            store.trash_entry(ReferenceId(1))?,
            store.trash_entry(ReferenceId(3))?,
        ];
        store.delete_permanently(&entries)?;
        let remaining = store
            .db
            .prepare("SELECT rowid FROM search_index")?
            .query_map([], |row| row.get::<_, i64>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(remaining, [2]);
        Ok(())
    }
}
