//! A rebuildable sidecar, deliberately absent from library schema and backups.
//! A restored database must not inherit an old generation at the same path.
use crate::{Result, SqliteStore, StorageError, attachments::local_entry, schema};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const ID: i32 = i32::from_be_bytes(*b"SVEC");
const VERSION: i32 = 1;
const TABLES: [(&str, &str); 3] = [
    ("selection", "CREATE TABLE selection (
        owner TEXT PRIMARY KEY, generation TEXT NOT NULL, profile TEXT NOT NULL
    ) STRICT, WITHOUT ROWID"),
    ("spaces", "CREATE TABLE spaces (
        owner TEXT NOT NULL, generation TEXT NOT NULL, dimension INTEGER NOT NULL CHECK(dimension>0),
        PRIMARY KEY(owner,generation)
    ) STRICT, WITHOUT ROWID"),
    ("vectors", "CREATE TABLE vectors (
        owner TEXT NOT NULL, generation TEXT NOT NULL, item TEXT NOT NULL, fingerprint TEXT NOT NULL,
        data BLOB NOT NULL, checksum BLOB NOT NULL,
        PRIMARY KEY(owner,generation,item,fingerprint),
        FOREIGN KEY(owner,generation) REFERENCES spaces ON DELETE CASCADE
    ) STRICT, WITHOUT ROWID"),
];

fn invalid() -> StorageError {
    StorageError::InvalidField("vector cache")
}

fn path_for(library: &Path) -> Result<PathBuf> {
    let mut path = library.canonicalize()?.into_os_string();
    path.push(".vectors.sqlite3");
    Ok(path.into())
}

// Publish a fully initialized private file without taking ownership of an
// existing file, even if that file is empty or arrives during initialization.
fn initialize(path: &Path) -> Result<()> {
    let file = NamedTempFile::new_in(path.parent().ok_or_else(invalid)?)?;
    {
        let db = Connection::open_with_flags(file.path(), OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.pragma_update(None, "auto_vacuum", "FULL")?;
        db.pragma_update(None, "application_id", ID)?;
        db.pragma_update(None, "user_version", VERSION)?;
        for (_, sql) in TABLES {
            db.execute_batch(sql)?;
        }
    }
    match file.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(err) if err.error.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(err) => Err(err.error.into()),
    }
}

fn connect(path: &Path, mode: OpenFlags) -> Result<Connection> {
    if !local_entry(path)?.is_some_and(|meta| meta.is_file()) {
        return Err(invalid());
    }
    let db = Connection::open_with_flags(path, mode | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    db.pragma_update(None, "trusted_schema", false)?;
    db.pragma_update(None, "foreign_keys", true)?;
    let id: i32 = db.pragma_query_value(None, "application_id", |r| r.get(0))?;
    let version: i32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let objects: i64 = db.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))?;
    if id != ID || version != VERSION || objects != TABLES.len() as i64 {
        return Err(invalid());
    }
    for (name, sql) in TABLES {
        if !schema::optional_table(&db, name, sql, invalid())? {
            return Err(invalid());
        }
    }
    Ok(db)
}

fn valid(values: &[f32]) -> bool {
    values.iter().all(|n| n.is_finite()) && values.iter().any(|&n| n != 0.)
}

// Never feed truncated, zero, non-finite or silently damaged values to a
// ranker. A cache miss permits deterministic regeneration from source text.
fn read(
    db: &Connection,
    owner: &str,
    generation: &str,
    key: &str,
    fingerprint: &str,
    dimension: usize,
) -> Result<Option<Vec<f32>>> {
    let Some(bytes) = dimension.checked_mul(4).and_then(|n| i64::try_from(n).ok()) else {
        return Ok(None);
    };
    let mut stmt = db.prepare_cached(
        "SELECT data,checksum FROM vectors
         WHERE owner=?1 AND generation=?2 AND item=?3 AND fingerprint=?4 AND length(data)=?5",
    )?;
    let mut rows = stmt.query((owner, generation, key, fingerprint, bytes))?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let data = row.get_ref(0)?.as_blob().map_err(|_| invalid())?;
    let checksum = row.get_ref(1)?.as_blob().map_err(|_| invalid())?;
    if Sha256::digest(data).as_slice() != checksum {
        return Ok(None);
    }
    let values: Vec<_> = data
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(f32::from_le_bytes)
        .collect();
    Ok(valid(&values).then_some(values))
}

/// A handle to one library's active model profile and resumable generations.
pub struct Cache {
    db: Connection,
    owner: String,
}

impl Cache {
    /// Probe a recognized sidecar without creating it.
    pub fn exists(library: &Path) -> bool {
        path_for(library)
            .and_then(|path| connect(&path, OpenFlags::SQLITE_OPEN_READ_ONLY))
            .is_ok()
    }

    /// Open a cache beside an initialized library. Never write to the library.
    pub fn open(library: &Path) -> Result<Self> {
        let owner = SqliteStore::retention_identity(library)?;
        let path = path_for(library)?;
        if local_entry(&path)?.is_none() {
            initialize(&path)?;
        }
        let db = connect(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        Ok(Self { db, owner })
    }

    /// Read the selected serialized model profile, if enabled.
    pub fn active(&self) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row(
                "SELECT profile FROM selection WHERE owner=?1",
                [&self.owner],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Return the generation owning the selected profile.
    pub fn active_generation(&self) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row(
                "SELECT generation FROM selection WHERE owner=?1",
                [&self.owner],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Fetch an embedding for exactly this purpose, generation and source revision.
    pub fn get(
        &self,
        generation: &str,
        key: &str,
        fingerprint: &str,
        dimension: usize,
    ) -> Result<Option<Vec<f32>>> {
        read(
            &self.db,
            &self.owner,
            generation,
            key,
            fingerprint,
            dimension,
        )
    }

    /// Durably checkpoint one FP32 result. No lock spans inference.
    pub fn put(
        &mut self,
        generation: &str,
        key: &str,
        fingerprint: &str,
        vector: &[f32],
    ) -> Result<()> {
        if !valid(vector)
            || [generation, key, fingerprint]
                .iter()
                .any(|s| s.trim().is_empty())
        {
            return Err(invalid());
        }
        let data: Vec<_> = vector.iter().flat_map(|n| n.to_le_bytes()).collect();
        let checksum = Sha256::digest(&data);
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.prepare_cached("INSERT INTO spaces VALUES(?1,?2,?3) ON CONFLICT DO NOTHING")?
            .execute((&self.owner, generation, vector.len() as i64))?;
        let rows = tx
            .prepare_cached(
                "INSERT INTO vectors SELECT owner,generation,?3,?4,?5,?6 FROM spaces
           WHERE owner=?1 AND generation=?2 AND dimension=?7
           ON CONFLICT DO UPDATE SET data=excluded.data,checksum=excluded.checksum",
            )?
            .execute((
                &self.owner,
                generation,
                key,
                fingerprint,
                data,
                checksum.as_slice(),
                vector.len() as i64,
            ))?;
        if rows != 1 {
            return Err(invalid());
        }
        tx.commit()?;
        Ok(())
    }

    /// Verify every required key and fingerprint before atomically switching.
    /// The supplied profile is already validated by the inference provider.
    pub fn activate(
        &mut self,
        generation: &str,
        profile: &str,
        expected: &[(String, String)],
    ) -> Result<()> {
        if generation.trim().is_empty() || profile.trim().is_empty() {
            return Err(invalid());
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !expected.is_empty() {
            let dimension: u32 = tx.query_row(
                "SELECT dimension FROM spaces WHERE owner=?1 AND generation=?2",
                (&self.owner, generation),
                |r| r.get(0),
            )?;
            let mut keys = HashSet::new();
            for (key, fingerprint) in expected {
                if !keys.insert(key)
                    || read(
                        &tx,
                        &self.owner,
                        generation,
                        key,
                        fingerprint,
                        dimension as usize,
                    )?
                    .is_none()
                {
                    return Err(invalid());
                }
            }
        }
        tx.execute(
            "INSERT INTO selection VALUES(?1,?2,?3)
             ON CONFLICT DO UPDATE SET generation=excluded.generation,profile=excluded.profile",
            (&self.owner, generation, profile),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Stop using a model without losing any cached work.
    pub fn disable(&mut self) -> Result<()> {
        self.db
            .execute("DELETE FROM selection WHERE owner=?1", [&self.owner])?;
        Ok(())
    }

    /// Forget a cancelled build. Never discard the current serving generation.
    pub fn discard(&mut self, generation: &str) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx
            .prepare("SELECT 1 FROM selection WHERE owner=?1 AND generation=?2")?
            .exists((&self.owner, generation))?
        {
            return Err(invalid());
        }
        tx.execute(
            "DELETE FROM spaces WHERE owner=?1 AND generation=?2",
            (&self.owner, generation),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Remove this library's cached generations and selection together.
    pub fn clear(&mut self) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM selection WHERE owner=?1", [&self.owner])?;
        tx.execute("DELETE FROM spaces WHERE owner=?1", [&self.owner])?;
        tx.commit()?;
        Ok(())
    }
}
