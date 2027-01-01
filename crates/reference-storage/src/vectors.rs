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

/// Maximum number of rows read or committed in one cache transaction.
pub const BATCH_LIMIT: usize = 128;

const ID: i32 = i32::from_be_bytes(*b"SVEC");
const VERSION: i32 = 2;
const CONTROL: &str = "CREATE TABLE control (
    owner TEXT PRIMARY KEY, revision TEXT NOT NULL,
    pending TEXT NOT NULL DEFAULT '', failure TEXT NOT NULL DEFAULT ''
) STRICT, WITHOUT ROWID";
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
        db.execute_batch(CONTROL)?;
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
    let tx = db.unchecked_transaction()?;
    let id: i32 = tx.pragma_query_value(None, "application_id", |r| r.get(0))?;
    let version: i32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let objects: i64 = db.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))?;
    if id != ID
        || !matches!(version, 1 | VERSION)
        || objects != TABLES.len() as i64 + i64::from(version == VERSION)
        || (version == VERSION && !schema::optional_table(&db, "control", CONTROL, invalid())?)
    {
        return Err(invalid());
    }
    for (name, sql) in TABLES {
        if !schema::optional_table(&db, name, sql, invalid())? {
            return Err(invalid());
        }
    }
    // Upgrade only after validating the complete v1 schema. Read-only probes
    // must work without writing to a library opened for the first time.
    if version == 1 && mode.contains(OpenFlags::SQLITE_OPEN_READ_WRITE) {
        tx.execute_batch(CONTROL)?;
        tx.pragma_update(None, "user_version", VERSION)?;
    }
    tx.commit()?;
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

type Selection = Option<(String, String)>;

/// Opaque library-bound settings receipt. A new random revision is issued
/// for every settings write, even when a user switches A -> B -> A.
#[derive(Clone, PartialEq, Eq)]
pub struct Revision {
    owner: String,
    selected: Selection,
    serial: Option<String>,
}

impl Revision {
    fn enabled(&self) -> Result<&str> {
        self.selected
            .as_ref()
            .filter(|(_, p)| !p.is_empty())
            .map(|(generation, _)| generation.as_str())
            .ok_or_else(invalid)
    }

    fn read(db: &Connection, owner: &str) -> Result<Self> {
        let selected = db
            .query_row(
                "SELECT generation,profile FROM selection WHERE owner=?1",
                [owner],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let version: i32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let serial = if version == 1 {
            None
        } else {
            db.query_row(
                "SELECT revision FROM control WHERE owner=?1",
                [owner],
                |r| r.get(0),
            )
            .optional()?
        };
        Ok(Self {
            owner: owner.to_owned(),
            selected,
            serial,
        })
    }

    fn replace(db: &Connection, owner: &str) -> Result<Self> {
        db.execute(
            "INSERT INTO control(owner,revision) VALUES(?1,hex(randomblob(16)))
                    ON CONFLICT(owner) DO UPDATE SET revision=excluded.revision",
            [owner],
        )?;
        Self::read(db, owner)
    }
}

fn disable(db: &Connection, owner: &str) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO selection VALUES(?1,hex(randomblob(16)),'')",
        [owner],
    )?;
    Ok(())
}

fn require_selection(db: &Connection, owner: &str, expected: &Revision) -> Result<()> {
    if &Revision::read(db, owner)? != expected {
        return Err(StorageError::InvalidField(
            "model selection changed. Reload and resume",
        ));
    }
    Ok(())
}

/// Model selection observed in a read-only probe of this library's cache.
#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    /// No sidecar file exists.
    Absent,
    /// No model selected for this library, including interrupted first builds.
    Disabled {
        /// Changes on each disable or clear, even before the first activation.
        marker: Option<String>,
    },
    /// Profile and generation read from the same SQLite row.
    Active {
        /// Identity of the model's vector space.
        generation: String,
        /// Serialized model settings.
        profile: String,
    },
}

/// A handle to one library's active model profile and resumable generations.
pub struct Cache {
    db: Connection,
    owner: String,
    observed: Revision,
}

impl Cache {
    /// Read the selection without creating a cache. An unrecognized, unreadable
    /// or linked file is an error and must not be treated as an absent cache.
    pub fn probe(library: &Path) -> Result<Status> {
        Self::review(library).map(|(status, _)| status)
    }

    /// Read the current choice and its authorization receipt at the same
    /// snapshot. An absent sidecar is still bound to this library.
    pub fn review(library: &Path) -> Result<(Status, Revision)> {
        let owner = SqliteStore::retention_identity(library)?;
        let path = path_for(library)?;
        if local_entry(&path)?.is_none() {
            return Ok((
                Status::Absent,
                Revision {
                    owner,
                    selected: None,
                    serial: None,
                },
            ));
        }
        let mut db = connect(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let tx = db.transaction()?;
        let receipt = Revision::read(&tx, &owner)?;
        tx.commit()?;
        let status = match receipt.selected.clone() {
            None => Status::Disabled { marker: None },
            Some((generation, profile)) if profile.is_empty() => Status::Disabled {
                marker: Some(generation),
            },
            Some((generation, profile)) => Status::Active {
                generation,
                profile,
            },
        };
        Ok((status, receipt))
    }

    /// Check the receipt shown in a settings form before starting a job.
    /// The write itself will check this same receipt again under lock.
    pub fn matches(&self, review: &Revision) -> bool {
        &self.observed == review
    }

    /// Open a cache beside an initialized library. Never write to the library.
    pub fn open(library: &Path) -> Result<Self> {
        let owner = SqliteStore::retention_identity(library)?;
        let path = path_for(library)?;
        if local_entry(&path)?.is_none() {
            initialize(&path)?;
        }
        let mut db = connect(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let tx = db.transaction()?;
        let observed = Revision::read(&tx, &owner)?;
        tx.commit()?;
        Ok(Self {
            db,
            owner,
            observed,
        })
    }

    /// Read the selected serialized model profile, if enabled.
    pub fn active(&self) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row(
                "SELECT profile FROM selection WHERE owner=?1 AND profile<>''",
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
                "SELECT generation FROM selection WHERE owner=?1 AND profile<>''",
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

    /// Durably checkpoint one FP32 result unless another window changed the
    /// selection or cleared the cache since opening. No lock spans inference.
    pub fn put(
        &mut self,
        generation: &str,
        key: &str,
        fingerprint: &str,
        vector: &[f32],
    ) -> Result<()> {
        self.put_batch(generation, &[(key, fingerprint, vector)])
    }

    /// Read one bounded window at a single snapshot, preserving misses and order.
    pub fn get_batch(
        &mut self,
        generation: &str,
        keys: &[(String, String)],
        dimension: usize,
    ) -> Result<Vec<Option<Vec<f32>>>> {
        if keys.len() > BATCH_LIMIT {
            return Err(invalid());
        }
        let tx = self.db.transaction()?;
        require_selection(&tx, &self.owner, &self.observed)?;
        let rows = keys
            .iter()
            .map(|(key, stamp)| read(&tx, &self.owner, generation, key, stamp, dimension))
            .collect::<Result<Vec<_>>>()?;
        tx.commit()?;
        Ok(rows)
    }

    /// Commit one complete inference window. Validate and hash before locking.
    pub fn put_batch(&mut self, generation: &str, items: &[(&str, &str, &[f32])]) -> Result<()> {
        let dimension = items.first().ok_or_else(invalid)?.2.len();
        if generation.trim().is_empty() || items.len() > BATCH_LIMIT || dimension > 32768 {
            return Err(invalid());
        }
        let mut payload = Vec::with_capacity(items.len());
        for &(key, stamp, vector) in items {
            if key.trim().is_empty()
                || stamp.trim().is_empty()
                || vector.len() != dimension
                || !valid(vector)
            {
                return Err(invalid());
            }
            let data: Vec<_> = vector.iter().flat_map(|n| n.to_le_bytes()).collect();
            let checksum = Sha256::digest(&data);
            payload.push((key, stamp, data, checksum));
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require_selection(&tx, &self.owner, &self.observed)?;
        tx.prepare_cached("INSERT INTO spaces VALUES(?1,?2,?3) ON CONFLICT DO NOTHING")?
            .execute((&self.owner, generation, dimension as i64))?;
        {
            let mut insert = tx.prepare_cached(
                "INSERT INTO vectors SELECT owner,generation,?3,?4,?5,?6 FROM spaces
                 WHERE owner=?1 AND generation=?2 AND dimension=?7
                 ON CONFLICT DO UPDATE SET data=excluded.data,checksum=excluded.checksum",
            )?;
            for (key, stamp, data, checksum) in payload {
                if insert.execute((
                    &self.owner,
                    generation,
                    key,
                    stamp,
                    data,
                    checksum.as_slice(),
                    dimension as i64,
                ))? != 1
                {
                    return Err(invalid());
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Verify the selection seen at open, every required key and its fingerprint
    /// in the same write transaction before atomically switching.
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
        require_selection(&tx, &self.owner, &self.observed)?;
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
        let observed = Revision::replace(&tx, &self.owner)?;
        tx.execute(
            "UPDATE control SET pending='', failure='' WHERE owner=?1",
            [&self.owner],
        )?;
        tx.commit()?;
        self.observed = observed;
        Ok(())
    }

    /// Stop using a model without losing any cached work.
    pub fn disable(&mut self) -> Result<()> {
        self.stop(false)
    }

    /// Forget a cancelled build. Never discard the current serving generation.
    pub fn discard(&mut self, generation: &str) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require_selection(&tx, &self.owner, &self.observed)?;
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
        let observed = Revision::replace(&tx, &self.owner)?;
        tx.commit()?;
        self.observed = observed;
        Ok(())
    }

    /// Remove this library's cached generations and selection together.
    pub fn clear(&mut self) -> Result<()> {
        self.stop(true)
    }

    fn stop(&mut self, clear: bool) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require_selection(&tx, &self.owner, &self.observed)?;
        disable(&tx, &self.owner)?;
        tx.execute(
            "UPDATE control SET pending='', failure='' WHERE owner=?1",
            [&self.owner],
        )?;
        if clear {
            tx.execute("DELETE FROM spaces WHERE owner=?1", [&self.owner])?;
        }
        let observed = Revision::replace(&tx, &self.owner)?;
        tx.commit()?;
        self.observed = observed;
        Ok(())
    }
}

/// The current library's vector payload, excluding SQLite overhead and indexes.
#[derive(Default)]
pub struct Usage {
    /// Vectors in the selected generation, including obsolete revisions.
    pub active: u64,
    /// Encoded values stored for the selected generation.
    pub active_bytes: u64,
    /// Vectors in other, potentially resumable generations.
    pub retained: u64,
    /// Encoded values kept for other generations.
    pub retained_bytes: u64,
    /// A background sweep or update has yet to finish successfully.
    pub pending: bool,
    /// Last background error category, never the user's text or paths.
    pub failure: String,
    generations: std::collections::BTreeMap<String, (u64, u64)>,
}

impl Usage {
    /// Vector count and payload size for the trial generation if retained.
    pub fn retained_generation(&self, generation: &str) -> Option<(u64, u64)> {
        self.generations.get(generation).copied()
    }
}

/// The exact keys reviewed for deletion. Inactive builds are outside the plan.
#[derive(PartialEq, Eq)]
pub struct Cleanup {
    revision: Revision,
    keys: Vec<(String, String)>,
    bytes: u64,
}

impl Cleanup {
    /// Number of obsolete rows, excluding inactive generations.
    pub fn count(&self) -> usize {
        self.keys.len()
    }
    /// Number of bytes taken up by obsolete vectors.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

/// Only the worker that last claimed an update can acknowledge it.
pub struct Ticket {
    token: String,
    resume: bool,
}

impl Ticket {
    /// An unfinished earlier batch requires a sweep, including when another
    /// process acquired it between our initial check and the write lock.
    pub fn resume_required(&self) -> bool {
        self.resume
    }
}

impl Cache {
    /// Read a settings snapshot's footprint without creating a sidecar.
    pub fn usage(library: &Path, revision: &Revision) -> Result<Usage> {
        let path = path_for(library)?;
        let owner = SqliteStore::retention_identity(library)?;
        if local_entry(&path)?.is_none() {
            if revision.owner != owner || revision.selected.is_some() || revision.serial.is_some() {
                return Err(invalid());
            }
            return Ok(Usage::default());
        }
        let mut db = connect(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let tx = db.transaction()?;
        require_selection(&tx, &owner, revision)?;
        let mut usage = Usage::default();
        let active = revision
            .selected
            .as_ref()
            .filter(|(_, p)| !p.is_empty())
            .map(|(generation, _)| generation);
        {
            let mut query = tx.prepare(
                "SELECT generation, count(*), sum(length(data))
                FROM vectors WHERE owner=?1 GROUP BY generation",
            )?;
            let mut rows = query.query([&owner])?;
            while let Some(row) = rows.next()? {
                let generation = row.get::<_, String>(0)?;
                let n = row.get::<_, i64>(1)?.unsigned_abs();
                let bytes = row.get::<_, i64>(2)?.unsigned_abs();
                if Some(&generation) == active {
                    usage.active = n;
                    usage.active_bytes = bytes;
                } else {
                    usage.generations.insert(generation, (n, bytes));
                    usage.retained += n;
                    usage.retained_bytes += bytes;
                }
            }
        }
        if revision.serial.is_some() {
            (usage.pending, usage.failure) = tx.query_row(
                "SELECT pending<>'',failure FROM control WHERE owner=?1",
                [&owner],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
        }
        tx.commit()?;
        Ok(usage)
    }

    /// Match a complete, freshly resolved set of active input keys. No other
    /// generation can be selected by the caller or included in the result.
    pub fn inspect(&mut self, current: &[(String, String)]) -> Result<Cleanup> {
        let generation = self.observed.enabled()?;
        let keep: HashSet<_> = current.iter().collect();
        let tx = self.db.transaction()?;
        require_selection(&tx, &self.owner, &self.observed)?;
        let mut plan = Cleanup {
            revision: self.observed.clone(),
            keys: Vec::new(),
            bytes: 0,
        };
        {
            let mut query = tx.prepare(
                "SELECT item,fingerprint,length(data) FROM vectors
                    WHERE owner=?1 AND generation=?2 ORDER BY item,fingerprint",
            )?;
            let mut rows = query.query((&self.owner, generation))?;
            while let Some(row) = rows.next()? {
                let key = (row.get(0)?, row.get(1)?);
                if !keep.contains(&key) {
                    plan.keys.push(key);
                    plan.bytes += row.get::<_, i64>(2)?.unsigned_abs();
                }
            }
        }
        tx.commit()?;
        Ok(plan)
    }

    /// Remove only the reviewed versions. Another window's changes invalidate
    /// the receipt, and rows inserted since the preview are never swept up.
    pub fn prune(&mut self, plan: &Cleanup) -> Result<()> {
        if !self.matches(&plan.revision) {
            return Err(invalid());
        }
        let generation = plan.revision.enabled()?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require_selection(&tx, &self.owner, &self.observed)?;
        {
            let mut delete = tx.prepare(
                "DELETE FROM vectors WHERE owner=?1 AND generation=?2
                     AND item=?3 AND fingerprint=?4",
            )?;
            for (key, stamp) in &plan.keys {
                if delete.execute((&self.owner, generation, key, stamp))? != 1 {
                    return Err(invalid());
                }
            }
        }
        let observed = Revision::replace(&tx, &self.owner)?;
        tx.commit()?;
        self.observed = observed;
        Ok(())
    }

    /// Check one library's restart marker without scanning its vectors.
    pub fn needs_update(&self) -> Result<bool> {
        Ok(self
            .db
            .prepare("SELECT 1 FROM control WHERE owner=?1 AND pending<>''")?
            .exists([&self.owner])?)
    }

    /// Check whether this library still has the given worker's restart marker.
    pub fn owns_update(&self, ticket: &Ticket) -> Result<bool> {
        Ok(self
            .db
            .prepare("SELECT 1 FROM control WHERE owner=?1 AND pending=?2")?
            .exists((&self.owner, &ticket.token))?)
    }

    /// Mark a background batch before its idle delay. A crash leaves a
    /// restart marker; user metadata and model settings are not modified.
    pub fn begin_update(&mut self) -> Result<Ticket> {
        self.observed.enabled()?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require_selection(&tx, &self.owner, &self.observed)?;
        let resume = tx
            .prepare("SELECT 1 FROM control WHERE owner=?1 AND pending<>''")?
            .exists([&self.owner])?;
        let token = tx.query_row(
            "INSERT INTO control(owner,revision,pending) VALUES(?1,hex(randomblob(16)),hex(randomblob(16)))
             ON CONFLICT(owner) DO UPDATE SET pending=excluded.pending RETURNING pending",
             [&self.owner], |row| row.get(0))?;
        let observed = Revision::read(&tx, &self.owner)?;
        tx.commit()?;
        self.observed = observed;
        Ok(Ticket { token, resume })
    }

    /// Mark a successful batch complete, or keep its failure for the next
    /// application start. Superseded workers cannot clear a newer marker.
    pub fn end_update(&self, ticket: &Ticket, failure: Option<&str>) -> Result<()> {
        self.db.execute(
            "UPDATE control SET failure=?3, pending=CASE WHEN ?3='' THEN '' ELSE pending END
             WHERE owner=?1 AND pending=?2",
            (&self.owner, &ticket.token, failure.unwrap_or_default()),
        )?;
        Ok(())
    }
}

impl SqliteStore {
    /// Read live work ids in small, stable pages for idle reconciliation.
    pub fn vector_page(&self, after: i64) -> Result<Vec<reference_domain::ReferenceId>> {
        Ok(self
            .db
            .prepare(
                "SELECT id FROM works WHERE id>?1 AND NOT EXISTS
            (SELECT 1 FROM trash WHERE work_id=works.id) ORDER BY id LIMIT 64",
            )?
            .query_map([after], |row| {
                Ok(reference_domain::ReferenceId(row.get(0)?))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vectors_do_not_override_a_newer_model_choice()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("library");
        SqliteStore::open(&file)?;
        let mut settings = Cache::open(&file)?;
        settings.activate("old", "small", &[])?;
        let mut build = Cache::open(&file)?;
        settings.disable()?;
        assert!(build.activate("new", "base", &[]).is_err());
        assert_eq!(settings.active()?, None);
        let mut build = Cache::open(&file)?;
        settings.activate("new", "base", &[])?;
        assert!(build.activate("old", "small", &[]).is_err());
        assert_eq!(settings.active()?.as_deref(), Some("base"));
        let mut build = Cache::open(&file)?;
        settings.clear()?;
        assert!(build.put("new", "title", "v1", &[1.]).is_err());
        assert!(build.activate("new", "base", &[]).is_err());
        assert_eq!(settings.get("new", "title", "v1", 1)?, None);
        assert_eq!(settings.active()?, None);
        // Clear during a first installation matters even without an active model.
        let mut initial = Cache::open(&file)?;
        settings.clear()?;
        assert!(initial.activate("old", "small", &[]).is_err());
        assert_eq!(initial.active_generation()?, None);
        Ok(())
    }
}
