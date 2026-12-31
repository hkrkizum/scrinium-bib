//! Optional, content-addressed BM25 data. No index writes to the user's library.
use crate::{Result, SqliteStore, StorageError, attachments::local_entry, schema};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};
use tempfile::NamedTempFile;

const ID: i32 = i32::from_be_bytes(*b"SLEX");
const SQL: &str = "CREATE TABLE terms (input BLOB PRIMARY KEY,data BLOB NOT NULL,checksum BLOB NOT NULL) STRICT, WITHOUT ROWID";
fn invalid() -> StorageError {
    StorageError::InvalidField("term cache")
}

/// Disposable library-local counts. The calling search can always compute them directly.
pub struct TermCache {
    db: Connection,
    owner: String,
}
impl TermCache {
    /// Never adopt an unknown database or follow a link to another file.
    pub fn open(library: &Path) -> Result<Self> {
        let owner = SqliteStore::retention_identity(library)?;
        let mut name = library.canonicalize()?.into_os_string();
        name.push(".bm25.sqlite3");
        let path = Path::new(&name);
        if local_entry(path)?.is_none() {
            let tmp = NamedTempFile::new_in(path.parent().ok_or_else(invalid)?)?;
            {
                let db = Connection::open(tmp.path())?;
                db.pragma_update(None, "application_id", ID)?;
                db.execute_batch(SQL)?;
            }
            tmp.persist_noclobber(path).map_err(|e| e.error)?;
        }
        if !local_entry(path)?.is_some_and(|m| m.is_file()) {
            return Err(invalid());
        }
        let db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.busy_timeout(Duration::ZERO)?;
        db.pragma_update(None, "trusted_schema", false)?;
        let id: i32 = db.pragma_query_value(None, "application_id", |r| r.get(0))?;
        let objects: i64 = db.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))?;
        if id != ID || objects != 1 || !schema::optional_table(&db, "terms", SQL, invalid())? {
            return Err(invalid());
        }
        db.pragma_update(None, "max_page_count", 32768)?;
        Ok(Self { db, owner })
    }

    /// Hash the ordered input, preserving passage boundaries and the tokenizer revision.
    pub fn block<'a>(&self, texts: impl IntoIterator<Item = &'a str>, singles: bool) -> [u8; 32] {
        let mut hash = Sha256::new()
            .chain_update(b"lexical-block-v1")
            .chain_update(self.owner.as_bytes())
            .chain_update([u8::from(singles)]);
        for text in texts {
            hash.update((text.len() as u64).to_le_bytes());
            hash.update(text);
        }
        hash.finalize().into()
    }

    /// A damaged row is a cache miss, never evidence of a match.
    pub fn fetch(&self, key: &[u8; 32]) -> Result<Option<Vec<u8>>> {
        let mut stmt = self.db.prepare_cached(
            "SELECT data,checksum FROM terms WHERE input=?1 AND length(data)<=4194304",
        )?;
        let row: Option<(Vec<u8>, Vec<u8>)> = stmt
            .query_row([key], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        Ok(row.and_then(|(data, checksum)| {
            (Sha256::new()
                .chain_update(key)
                .chain_update(&data)
                .finalize()
                .as_slice()
                == checksum)
                .then_some(data)
        }))
    }

    /// Commit only one batch. No transaction spans inference or PDF extraction.
    pub fn save(&mut self, rows: &[([u8; 32], Vec<u8>)]) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let tx = self.db.transaction()?;
        {
            let mut stmt = tx.prepare_cached("INSERT OR REPLACE INTO terms VALUES (?1,?2,?3)")?;
            for (key, data) in rows {
                if data.len() <= 4194304 {
                    let sum = Sha256::new()
                        .chain_update(key)
                        .chain_update(data)
                        .finalize();
                    stmt.execute((key, data, sum.as_slice()))?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corruption_and_unrelated_files_never_supply_terms()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library");
        SqliteStore::open(&path)?;
        let mut cache = TermCache::open(&path)?;
        let key = cache.block(["test"], false);
        cache.save(&[(key, vec![1])])?;
        cache.db.execute("UPDATE terms SET data=x'02'", [])?;
        assert_eq!(cache.fetch(&key)?, None);
        cache.db.execute("CREATE TABLE unrelated(x)", [])?;
        assert!(TermCache::open(&path).is_err());
        Ok(())
    }
}
