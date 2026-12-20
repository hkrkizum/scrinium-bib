use std::collections::HashMap;

use reference_domain::{MetadataField, Reference};
use rusqlite::{Connection, Transaction, params, params_from_iter};

use crate::{Result, StorageError};

/// Load ordered fields separately so repeated authors never multiply metadata.
pub(super) fn read(db: &Connection, records: &mut [Reference]) -> Result<()> {
    for page in records.chunks_mut(500) {
        let ids = page.iter().map(|r| r.id.0).collect::<Vec<_>>();
        let positions: HashMap<_, _> = ids.iter().copied().zip(0..).collect();
        let placeholders = std::iter::repeat_n("?", ids.len())
            .collect::<Vec<_>>()
            .join(",");
        let mut query = db.prepare_cached(&format!(
            "SELECT work_id, position, name, value, author FROM work_metadata
             WHERE work_id IN ({placeholders}) ORDER BY work_id, position"
        ))?;
        let mut rows = query.query(params_from_iter(ids))?;
        while let Some(row) = rows.next()? {
            let id = row.get::<_, i64>(0)?;
            let &position = positions
                .get(&id)
                .ok_or(StorageError::InvalidField("work_id"))?;
            let work = &mut page[position].bibliography;
            let author = row
                .get::<_, Option<i64>>(4)?
                .map(usize::try_from)
                .transpose()
                .map_err(|_| StorageError::InvalidField("metadata author"))?;
            if usize::try_from(row.get::<_, i64>(1)?).ok() != Some(work.metadata.len())
                || author.is_some_and(|i| i >= work.authors.len())
            {
                return Err(StorageError::InvalidField("metadata position"));
            }
            work.metadata.push(MetadataField {
                name: row.get(2)?,
                value: row.get(3)?,
                author,
            });
        }
    }
    Ok(())
}

/// Store repeated fields as separate rows. Author references are checked at
/// commit, after any replacement of the ordered authors in this transaction.
pub(super) fn insert(tx: &Transaction<'_>, id: i64, fields: &[MetadataField]) -> Result<()> {
    if fields.is_empty() {
        return Ok(());
    }
    let mut insert = tx.prepare(
        "INSERT INTO work_metadata (work_id, position, name, value, author) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (position, field) in (0_i64..).zip(fields) {
        let author = field
            .author
            .map(i64::try_from)
            .transpose()
            .map_err(|_| StorageError::InvalidField("metadata author"))?;
        insert.execute(params![id, position, field.name, field.value, author])?;
    }
    Ok(())
}
