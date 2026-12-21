use reference_application::{LabelError, LabelStore};
use reference_domain::{Label, LabelId, LabelKind, ReferenceId};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::{SqliteStore, StorageError, check_schema};

type WriteResult<T> = Result<T, LabelError<StorageError>>;

// SQLite retries a waiting writer with backoff. Without a gap, a long import
// can repeatedly reacquire the reservation while the foreground worker sleeps.
static WAITING: AtomicUsize = AtomicUsize::new(0);

pub(super) fn yield_to_classifier() {
    if WAITING.load(Ordering::Relaxed) > 0 {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn storage(error: impl Into<StorageError>) -> LabelError<StorageError> {
    LabelError::Storage(error.into())
}

fn kind_name(kind: LabelKind) -> &'static str {
    match kind {
        LabelKind::Collection => "collection",
        LabelKind::Tag => "tag",
    }
}

/// Read all labels from the same snapshot as the visible works.
pub(super) fn read_labels(db: &Connection) -> crate::Result<Vec<Label>> {
    let mut statement = db.prepare("SELECT id, kind, name FROM labels ORDER BY kind, name, id")?;
    let mut rows = statement.query([])?;
    let mut labels = Vec::new();
    while let Some(row) = rows.next()? {
        let kind = match row.get::<_, String>(1)?.as_str() {
            "collection" => LabelKind::Collection,
            "tag" => LabelKind::Tag,
            _ => return Err(StorageError::InvalidField("label kind")),
        };
        labels.push(Label {
            id: LabelId(row.get(0)?),
            kind,
            name: row.get(2)?,
        });
    }
    Ok(labels)
}

impl SqliteStore {
    fn write_labels<T>(
        &mut self,
        change: impl FnOnce(&Transaction<'_>) -> WriteResult<T>,
    ) -> WriteResult<T> {
        WAITING.fetch_add(1, Ordering::Relaxed);
        let reservation = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate);
        WAITING.fetch_sub(1, Ordering::Relaxed);
        let tx = reservation.map_err(storage)?;
        check_schema(&tx, false).map_err(storage)?;
        let result = change(&tx)?;
        tx.commit().map_err(storage)?;
        Ok(result)
    }
}

impl LabelStore for SqliteStore {
    fn labels(&self) -> crate::Result<Vec<Label>> {
        read_labels(&self.db)
    }

    fn create_label(&mut self, kind: LabelKind, name: &str) -> WriteResult<Label> {
        self.write_labels(|tx| {
            let id = tx
                .query_row(
                    "INSERT INTO labels (kind, name) VALUES (?1, ?2)
                     ON CONFLICT(kind, name) DO NOTHING RETURNING id",
                    (kind_name(kind), name),
                    |row| row.get(0),
                )
                .optional()
                .map_err(storage)?
                .ok_or(LabelError::DuplicateName)?;
            Ok(Label {
                id: LabelId(id),
                kind,
                name: name.to_owned(),
            })
        })
    }

    fn rename_label(&mut self, original: &Label, name: &str) -> WriteResult<Label> {
        self.write_labels(|tx| {
            let id = original.id.0;
            let unchanged: bool = tx
                .query_row(
                    "SELECT kind = ?2 AND name = ?3 FROM labels WHERE id = ?1",
                    (id, kind_name(original.kind), &original.name),
                    |row| row.get(0),
                )
                .optional()
                .map_err(storage)?
                .ok_or(LabelError::NotFound)?;
            if !unchanged {
                return Err(LabelError::Conflict);
            }
            let changed = tx
                .execute(
                    "UPDATE labels SET name = ?2 WHERE id = ?1
                     AND NOT EXISTS (
                         SELECT 1 FROM labels WHERE kind = ?3 AND name = ?2 AND id != ?1
                     )",
                    (id, name, kind_name(original.kind)),
                )
                .map_err(storage)?;
            if changed == 0 {
                return Err(LabelError::DuplicateName);
            }
            Ok(Label {
                id: original.id,
                kind: original.kind,
                name: name.to_owned(),
            })
        })
    }

    fn set_membership(
        &mut self,
        label: LabelId,
        ids: &[ReferenceId],
        assigned: bool,
    ) -> WriteResult<()> {
        self.write_labels(|tx| {
            if !tx
                .prepare("SELECT 1 FROM labels WHERE id = ?1")
                .map_err(storage)?
                .exists([label.0])
                .map_err(storage)?
            {
                return Err(LabelError::NotFound);
            }
            let mut work = tx
                .prepare(
                    "SELECT 1 FROM works WHERE id = ?1
                     AND NOT EXISTS (SELECT 1 FROM trash WHERE work_id = ?1)",
                )
                .map_err(storage)?;
            let mut change = tx
                .prepare(if assigned {
                    "INSERT INTO work_labels (work_id, label_id) VALUES (?1, ?2)
                     ON CONFLICT(work_id, label_id) DO NOTHING"
                } else {
                    "DELETE FROM work_labels WHERE work_id = ?1 AND label_id = ?2"
                })
                .map_err(storage)?;
            for id in ids {
                if !work.exists([id.0]).map_err(storage)? {
                    return Err(LabelError::NotFound);
                }
                change.execute((id.0, label.0)).map_err(storage)?;
            }
            Ok(())
        })
    }
}
