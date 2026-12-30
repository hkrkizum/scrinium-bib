//! SQLite storage for a local reference library.

/// Validate advanced search expressions and exchange editable conditions.
pub mod advanced;
mod attachments;
mod backup;
pub mod duplicates;
mod exports;
mod index;
mod labels;
mod metadata;
mod migration;
/// Portable citation keys and attachment naming.
pub mod naming;
mod search;
mod sort;
/// Preview, apply and audit local bibliographic file imports.
pub mod transfer;
mod trash;
mod viewport;
mod word;
mod writers;

pub use crate::attachments::{
    Attachment, AttachmentMode, AttachmentReview, AttachmentRole, RelinkReview,
};
pub use crate::attachments::{AttachmentAudit, AttachmentHealth, AttachmentMatch};
pub use crate::backup::{BackupReport, BackupReview, BackupStats, MissingPdf, RestoreOptions};

use std::path::Path;

use reference_application::{EditOutcome, ReferenceEditor, ReferenceStore};
use reference_domain::{Author, Bibliography, CitationKey, Reference, ReferenceId, ReferenceKind};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use thiserror::Error;

use crate::migration::check_schema;

/// Reasons why a library operation could not complete.
#[derive(Debug, Error)]
pub enum StorageError {
    /// A temporary database cannot retain a library across sessions.
    #[error("a persistent library file is required")]
    TemporaryDatabase,
    /// The file is not a supported scrinium-bib library.
    #[error("unrecognized library or unsupported schema version {0}")]
    UnsupportedSchema(i32),
    /// A library or attachment file operation failed.
    #[error("library file operation failed")]
    Backup(#[from] std::io::Error),
    /// The requested attachment cannot be read, stored or changed safely.
    #[error("invalid or unavailable attachment")]
    Attachment,
    /// A replayed PDF or the current copy differs from the recorded SHA-256.
    #[error("attachment does not match the recorded PDF hash")]
    AttachmentHashMismatch,
    /// A source PDF no longer matches the reviewed import.
    #[error("import attachment has changed")]
    ImportAttachmentChanged {
        /// Zero-based position in the displayed preview.
        row: usize,
        /// Zero-based attachment position within that row.
        slot: usize,
    },
    /// The reviewed library has moved or been replaced.
    #[error("import destination has changed")]
    ImportTargetChanged,
    /// A snapshot is incomplete, inconsistent or has an unsafe target.
    #[error("invalid library snapshot or nonempty destination")]
    Snapshot,
    /// A stored value violates a domain invariant.
    #[error("invalid stored field: {0}")]
    InvalidField(&'static str),
    /// SQLite failed to open, read, or write the library.
    #[error("SQLite operation failed")]
    Sqlite(#[from] rusqlite::Error),
}

impl StorageError {
    const STALE_IMPORT: &'static str = "stale import preview";

    /// Whether SQLite reported another operation holding a required lock.
    pub fn is_busy(&self) -> bool {
        use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
        matches!(self, Self::Sqlite(e) if matches!(e.sqlite_error_code(), Some(DatabaseBusy | DatabaseLocked)))
    }

    /// Whether the confirmed source or a matching decision needs a new preview.
    pub fn is_stale_import(&self) -> bool {
        matches!(
            self,
            Self::InvalidField(Self::STALE_IMPORT)
                | Self::ImportTargetChanged
                | Self::ImportAttachmentChanged { .. }
        )
    }
}

type Result<T> = std::result::Result<T, StorageError>;

/// SQLite connection for a single library file.
pub struct SqliteStore {
    db: Connection,
}

impl SqliteStore {
    /// Open or create a persistent library. Before upgrading the schema, save a
    /// recovery copy alongside the original without replacing older copies.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::connect(Connection::open(path)?, true)
    }

    /// Open an existing library, allowing upgrades but never initialization.
    pub fn open_existing(path: impl AsRef<Path>) -> Result<Self> {
        Self::from_connection(Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )?)
    }

    fn from_connection(db: Connection) -> Result<Self> {
        Self::connect(db, false)
    }

    fn connect(db: Connection, create: bool) -> Result<Self> {
        Self::connect_checked(db, create, |_| Ok(()))
    }

    fn connect_checked(
        mut db: Connection,
        create: bool,
        check: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<()>,
    ) -> Result<Self> {
        if db.path() == Some("") {
            return Err(StorageError::TemporaryDatabase);
        }
        db.pragma_update(None, "foreign_keys", true)?;
        index::register_functions(&db)?;
        let tx = writers::foreground(&mut db)?;
        check(&tx)?;
        if !create && tx.pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))? == 0
        {
            return Err(StorageError::UnsupportedSchema(0));
        }
        check_schema(&tx, true)?;
        attachments::recover(&tx)?;
        tx.commit()?;
        Ok(Self { db })
    }
}

impl ReferenceStore for SqliteStore {
    type Error = StorageError;

    fn insert(&mut self, key: &CitationKey, work: &Bibliography) -> Result<Option<ReferenceId>> {
        let tx = crate::writers::foreground(&mut self.db)?;
        check_schema(&tx, false)?;
        let result = insert_in(&tx, key, work)?;
        tx.commit()?;
        Ok(result)
    }

    fn list(&self) -> Result<Vec<Reference>> {
        // Keep authors and extended fields on the same snapshot.
        let tx = self.db.unchecked_transaction()?;
        let records = read_records(
            &tx,
            "WHERE NOT EXISTS (SELECT 1 FROM trash WHERE work_id = w.id)",
            "w.id",
            [],
        )?;
        tx.commit()?;
        Ok(records)
    }
}

impl ReferenceEditor for SqliteStore {
    fn replace(&mut self, original: &Reference, work: &Bibliography) -> Result<EditOutcome> {
        // Reserve the writer before comparing, including the ordered authors.
        let tx = crate::writers::foreground(&mut self.db)?;
        check_schema(&tx, false)?;
        let result = replace_in(&tx, original, work)?;
        tx.commit()?;
        Ok(result)
    }
}

fn read_records(
    db: &Connection,
    filter: &str,
    order: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<Reference>> {
    let mut query = db.prepare(&format!(
        "SELECT w.id, w.citation_key, w.kind, w.title, w.year, w.container_title, w.doi,
                d.pmid, d.abstract_text,
                a.position, a.family, a.given_name, a.organization
         FROM works w LEFT JOIN work_details d ON d.work_id = w.id
         LEFT JOIN authors a ON a.work_id = w.id
         {filter} ORDER BY {order}, a.position"
    ))?;
    let mut rows = query.query(params)?;
    let mut records: Vec<Reference> = Vec::new();
    while let Some(row) = rows.next()? {
        let id = ReferenceId(row.get("id")?);
        let record = match records.last_mut() {
            Some(last) if last.id == id => last,
            _ => records.push_mut(read_reference(id, row)?),
        };
        if row.get::<_, Option<i64>>("position")?.is_some() {
            let author = match row.get("organization")? {
                Some(name) => Author::Organization(name),
                None => Author::Person {
                    family: row.get("family")?,
                    given: row.get("given_name")?,
                },
            };
            record.bibliography.authors.push(author);
        }
    }
    metadata::read(db, &mut records)?;
    Ok(records)
}

fn read_reference(id: ReferenceId, row: &Row<'_>) -> Result<Reference> {
    let code = row
        .get_ref("kind")?
        .as_str()
        .map_err(|_| StorageError::InvalidField("kind"))?;
    let kind = ReferenceKind::from_code(code).ok_or(StorageError::InvalidField("kind"))?;
    Ok(Reference {
        id,
        citation_key: CitationKey::new(row.get::<_, String>("citation_key")?)
            .ok_or(StorageError::InvalidField("citation_key"))?,
        bibliography: Bibliography {
            kind,
            title: row.get("title")?,
            year: row.get("year")?,
            container_title: row.get("container_title")?,
            doi: row.get("doi")?,
            pmid: row.get("pmid")?,
            abstract_text: row.get("abstract_text")?,
            authors: Vec::new(),
            metadata: Vec::new(),
        },
    })
}

fn save_details(tx: &Transaction<'_>, id: i64, work: &Bibliography) -> Result<()> {
    if work.pmid.is_none() && work.abstract_text.is_none() {
        tx.execute("DELETE FROM work_details WHERE work_id = ?1", [id])?;
    } else {
        tx.execute(
            "INSERT INTO work_details (work_id, pmid, abstract_text) VALUES (?1, ?2, ?3)
             ON CONFLICT(work_id) DO UPDATE SET
                 pmid = excluded.pmid, abstract_text = excluded.abstract_text",
            params![id, work.pmid, work.abstract_text],
        )?;
    }
    Ok(())
}

fn insert_authors(tx: &Transaction<'_>, id: i64, authors: &[Author]) -> Result<()> {
    let mut insert = tx.prepare(
        "INSERT INTO authors (work_id, position, family, given_name, organization)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (position, author) in (0_i64..).zip(authors) {
        let (family, given, group) = match author {
            Author::Person { family, given } => (Some(family), Some(given), None),
            Author::Organization(name) => (None, None, Some(name)),
        };
        insert.execute(params![id, position, family, given, group])?;
    }
    Ok(())
}

// Import provenance and the corresponding write share a single commit.
fn insert_in(
    tx: &Transaction<'_>,
    key: &CitationKey,
    work: &Bibliography,
) -> Result<Option<ReferenceId>> {
    let id = tx
        .query_row(
            "INSERT INTO works (citation_key, kind, title, year, container_title, doi)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6
                 WHERE NOT EXISTS (SELECT 1 FROM retired_keys WHERE citation_key = ?1)
                 ON CONFLICT(citation_key) DO NOTHING RETURNING id",
            params![
                key.as_str(),
                work.kind.as_str(),
                work.title,
                work.year,
                work.container_title,
                work.doi
            ],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    let Some(id) = id else {
        return Ok(None);
    };
    insert_authors(tx, id, &work.authors)?;
    metadata::insert(tx, id, &work.metadata)?;
    if work.pmid.is_some() || work.abstract_text.is_some() {
        save_details(tx, id, work)?;
    }
    index::flush(tx)?;

    Ok(Some(ReferenceId(id)))
}

fn replace_in(
    tx: &Transaction<'_>,
    original: &Reference,
    work: &Bibliography,
) -> Result<EditOutcome> {
    let id = original.id.0;
    let current = read_records(
        tx,
        "WHERE w.id = ?1 AND NOT EXISTS (SELECT 1 FROM trash WHERE work_id = w.id)",
        "w.id",
        [id],
    )?;
    let Some(saved) = current.first() else {
        return Ok(EditOutcome::NotFound);
    };
    if saved != original {
        return Ok(EditOutcome::Conflict);
    }
    tx.execute(
        "UPDATE works SET kind = ?2, title = ?3, year = ?4, container_title = ?5, doi = ?6
             WHERE id = ?1",
        params![
            id,
            work.kind.as_str(),
            work.title,
            work.year,
            work.container_title,
            work.doi
        ],
    )?;
    if work.authors != original.bibliography.authors {
        tx.execute("DELETE FROM authors WHERE work_id = ?1", [id])?;
        insert_authors(tx, id, &work.authors)?;
    }
    if work.metadata != original.bibliography.metadata {
        tx.execute("DELETE FROM work_metadata WHERE work_id = ?1", [id])?;
        metadata::insert(tx, id, &work.metadata)?;
    }
    if work.pmid != original.bibliography.pmid
        || work.abstract_text != original.bibliography.abstract_text
    {
        save_details(tx, id, work)?;
    }
    index::flush(tx)?;

    Ok(EditOutcome::Updated)
}
