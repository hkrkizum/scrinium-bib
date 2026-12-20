//! SQLite storage for a local reference library.

mod search;

use std::path::Path;

use reference_application::{EditOutcome, ReferenceEditor, ReferenceStore};
use reference_domain::{Author, Bibliography, CitationKey, Reference, ReferenceId, ReferenceKind};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use thiserror::Error;

const APPLICATION_ID: i32 = i32::from_be_bytes(*b"SBIB");
const SCHEMA_VERSION: i32 = 1;

/// Reasons why a library operation could not complete.
#[derive(Debug, Error)]
pub enum StorageError {
    /// A temporary database cannot retain a library across sessions.
    #[error("a persistent library file is required")]
    TemporaryDatabase,
    /// The file is not a supported scrinium-bib library.
    #[error("unrecognized library or unsupported schema version {0}")]
    UnsupportedSchema(i32),
    /// A stored value violates a domain invariant.
    #[error("invalid stored field: {0}")]
    InvalidField(&'static str),
    /// SQLite failed to open, read, or write the library.
    #[error("SQLite operation failed")]
    Sqlite(#[from] rusqlite::Error),
}

type Result<T> = std::result::Result<T, StorageError>;

fn check_schema(tx: &Transaction<'_>, initialize: bool) -> Result<()> {
    let version = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let app = tx.pragma_query_value(None, "application_id", |row| row.get(0))?;
    match (app, version) {
        (APPLICATION_ID, SCHEMA_VERSION) => Ok(()),
        (0, 0) if initialize && !tx.prepare("SELECT 1 FROM sqlite_schema")?.exists([])? => {
            tx.execute_batch(include_str!("schema.sql"))?;
            tx.pragma_update(None, "application_id", APPLICATION_ID)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            Ok(())
        }
        _ => Err(StorageError::UnsupportedSchema(version)),
    }
}

/// SQLite connection for a single library file.
pub struct SqliteStore {
    db: Connection,
    indexed_version: Option<i64>,
}

impl SqliteStore {
    /// Open or create a file-backed library. Temporary databases are rejected.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let mut db = Connection::open(path)?;
        if db.path() == Some("") {
            return Err(StorageError::TemporaryDatabase);
        }
        db.pragma_update(None, "foreign_keys", true)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_schema(&tx, true)?;
        tx.commit()?;
        Ok(Self {
            db,
            indexed_version: None,
        })
    }
}

impl ReferenceStore for SqliteStore {
    type Error = StorageError;

    fn insert(&mut self, key: &CitationKey, work: &Bibliography) -> Result<Option<ReferenceId>> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_schema(&tx, false)?;
        let id = tx
            .query_row(
                "INSERT INTO works (citation_key, kind, title, year, container_title, doi)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(citation_key) DO NOTHING RETURNING id",
                params![
                    key.as_str(),
                    kind_name(work.kind),
                    work.title,
                    work.year,
                    work.container_title,
                    work.doi
                ],
                |row| row.get::<_, i64>(0),
            )
            .optional()?;
        let Some(id) = id else {
            tx.rollback()?;
            return Ok(None);
        };
        insert_authors(&tx, id, &work.authors)?;
        tx.commit()?;
        Ok(Some(ReferenceId(id)))
    }

    fn list(&self) -> Result<Vec<Reference>> {
        read_records(&self.db, "", "w.id", [])
    }
}

impl ReferenceEditor for SqliteStore {
    fn replace(&mut self, original: &Reference, work: &Bibliography) -> Result<EditOutcome> {
        // Reserve the writer before comparing, including the ordered authors.
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_schema(&tx, false)?;
        let id = original.id.0;
        let current = read_records(&tx, "WHERE w.id = ?1", "w.id", [id])?;
        let Some(saved) = current.first() else {
            tx.rollback()?;
            return Ok(EditOutcome::NotFound);
        };
        if saved != original {
            tx.rollback()?;
            return Ok(EditOutcome::Conflict);
        }
        tx.execute(
            "UPDATE works SET kind = ?2, title = ?3, year = ?4, container_title = ?5, doi = ?6
             WHERE id = ?1",
            params![
                id,
                kind_name(work.kind),
                work.title,
                work.year,
                work.container_title,
                work.doi
            ],
        )?;
        if work.authors != original.bibliography.authors {
            tx.execute("DELETE FROM authors WHERE work_id = ?1", [id])?;
            insert_authors(&tx, id, &work.authors)?;
        }
        if self.indexed_version.is_some() && work.title != original.bibliography.title {
            search::update_title(&tx, id, &work.title)?;
        }
        tx.commit()?;
        Ok(EditOutcome::Updated)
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
                a.position, a.family, a.given_name, a.organization
         FROM works w LEFT JOIN authors a ON a.work_id = w.id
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
    Ok(records)
}

fn kind_name(kind: ReferenceKind) -> &'static str {
    match kind {
        ReferenceKind::JournalArticle => "article-journal",
        ReferenceKind::Book => "book",
        ReferenceKind::Chapter => "chapter",
        ReferenceKind::Report => "report",
        ReferenceKind::Other => "other",
    }
}

fn read_reference(id: ReferenceId, row: &Row<'_>) -> Result<Reference> {
    let kind = match row
        .get_ref("kind")?
        .as_str()
        .map_err(|_| StorageError::InvalidField("kind"))?
    {
        "article-journal" => ReferenceKind::JournalArticle,
        "book" => ReferenceKind::Book,
        "chapter" => ReferenceKind::Chapter,
        "report" => ReferenceKind::Report,
        "other" => ReferenceKind::Other,
        _ => return Err(StorageError::InvalidField("kind")),
    };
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
            authors: Vec::new(),
        },
    })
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
