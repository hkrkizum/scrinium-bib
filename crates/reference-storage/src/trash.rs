use reference_application::{TrashEntry, TrashError, TrashStore};
use reference_domain::ReferenceId;
use rusqlite::{Transaction, TransactionBehavior};

use crate::{SqliteStore, StorageError, check_schema};

type WriteResult = Result<(), TrashError<StorageError>>;

fn storage(error: impl Into<StorageError>) -> TrashError<StorageError> {
    TrashError::Storage(error.into())
}

impl SqliteStore {
    fn write_trash(
        &mut self,
        change: impl FnOnce(&Transaction<'_>) -> rusqlite::Result<bool>,
    ) -> WriteResult {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        check_schema(&tx, false).map_err(storage)?;
        if !change(&tx).map_err(storage)? {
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
        if delete.execute([entry.id, entry.work_id.0])? != 1 {
            return Ok(false);
        }
    }
    Ok(true)
}

impl TrashStore for SqliteStore {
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

    fn restore(&mut self, entries: &[TrashEntry]) -> WriteResult {
        self.write_trash(|tx| remove_receipts(tx, entries))
    }

    fn delete_permanently(&mut self, entries: &[TrashEntry]) -> WriteResult {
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
                let id = [entry.work_id.0];
                tx.execute(
                    "INSERT INTO attachment_cleanup(path)
                     SELECT path FROM attachments
                     WHERE work_id=?1 AND mode='managed' AND path IS NOT NULL",
                    id,
                )?;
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
        self.cleanup_attachments().map_err(storage)
    }
}

#[cfg(test)]
mod tests {
    use reference_application::{ReferenceSearch, TrashEntry, TrashStore};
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
        let entries = store
            .db
            .prepare("SELECT id, work_id FROM trash")?
            .query_map([], |row| {
                Ok(TrashEntry {
                    id: row.get(0)?,
                    work_id: ReferenceId(row.get(1)?),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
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
