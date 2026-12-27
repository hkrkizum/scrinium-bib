//! A library-scoped opaque ID. Only explicit Word setup writes this extension.
//! Kept in SQLite so relocation and backup/restore preserve document bindings.

use crate::{
    Result, SqliteStore, StorageError,
    advanced::{self, Condition, FlatQuery},
    index, migration, read_records, search, writers,
};
use reference_application::{ListScope, PdfFilter, SearchFilter, SearchRequest, SearchSort};
use reference_domain::Reference;
use rusqlite::{Connection, OpenFlags, Transaction};
use rusqlite::{params, params_from_iter};
use std::path::Path;

impl SqliteStore {
    /// Bind an existing current library without creating or upgrading a database.
    pub fn bind_word(path: &Path) -> Result<String> {
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.pragma_update(None, "trusted_schema", false)?;
        let tx = writers::foreground(&mut db)?;
        migration::check_preview(&tx)?;
        if !tx
            .prepare("SELECT 1 FROM sqlite_schema WHERE name='word_identity' COLLATE NOCASE")?
            .exists([])?
        {
            tx.execute_batch(
                "CREATE TABLE word_identity(
                singleton INTEGER PRIMARY KEY CHECK(singleton=1),
                identity TEXT NOT NULL CHECK(length(identity)=32)
            ) STRICT;
            INSERT INTO word_identity VALUES (1, lower(hex(randomblob(16))));",
            )?;
        }
        let id = identity(&tx)?;
        tx.commit()?;
        Ok(id)
    }

    /// Verify the selected file still belongs to this Word binding, read-only.
    pub fn word_identity(path: &Path) -> Result<String> {
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.pragma_update(None, "trusted_schema", false)?;
        let tx = db.transaction()?;
        migration::check_preview(&tx)?;
        identity(&tx)
    }
}

fn identity(db: &Transaction<'_>) -> Result<String> {
    let id: String = db.query_row(
        "SELECT identity FROM word_identity WHERE singleton=1 AND
        (SELECT count(*) FROM word_identity)=1 AND
        (SELECT type FROM sqlite_schema WHERE name='word_identity')='table'",
        [],
        |r| r.get(0),
    )?;
    if id.len() != 32 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(StorageError::InvalidField("invalid Word library identity"));
    }
    Ok(id)
}

// Group ANDed tokens as quoted public-field alternatives. Never interpret
// user-entered operators, regular expressions or field names as query syntax.
fn alternatives(word: &str) -> String {
    let mut fields = vec!["title", "author", "journal", "doi", "pmid", "key"];
    if word.len() == 4 && word.bytes().all(|byte| byte.is_ascii_digit()) {
        fields.push("year");
    }
    let query = FlatQuery {
        any: true,
        terms: fields
            .into_iter()
            .map(|field| Condition {
                field: field.into(),
                value: word.into(),
                ..Default::default()
            })
            .collect(),
    };
    format!("({query})")
}

impl SqliteStore {
    /// The picker presents one small page and the total number of matches.
    pub const WORD_LIMIT: usize = 40;

    /// Read only the leading records in a single read-only SQLite snapshot.
    /// Count matching IDs without collecting them or loading labels and attachments.
    pub fn word_candidates(path: &Path, input: &str) -> Result<(usize, Vec<Reference>)> {
        if input.len() > 4096 {
            return Err(StorageError::InvalidField("word query"));
        }
        let query = input
            .split_whitespace()
            .map(alternatives)
            .collect::<Vec<_>>()
            .join(" AND ");
        let filter = if query.is_empty() {
            SearchFilter::TitleContains("")
        } else {
            advanced::inspect(&query).map_err(|_| StorageError::InvalidField("word query"))?;
            SearchFilter::Advanced(&query)
        };
        let request = SearchRequest {
            filter,
            sort: SearchSort::YearDescending,
            offset: 0,
            limit: Self::WORD_LIMIT as u32,
            generation: 0,
        };

        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.pragma_update(None, "trusted_schema", false)?;
        index::register_functions(&db)?;
        let tx = db.transaction()?;
        migration::check_preview(&tx)?;
        index::remember_schema(&tx)?;
        let plan = search::matched(&tx, request, ListScope::Active(None), PdfFilter::All)?;
        let (sql, _) = plan.list_sql(request);
        let mut ids = Vec::<i64>::with_capacity(Self::WORD_LIMIT);
        let limit = if query.is_empty() {
            i64::from(request.limit)
        } else {
            -1
        };
        let mut statement = tx.prepare(&sql)?;
        let mut rows = statement.query(params![plan.term, plan.label_id, limit])?;
        let mut count = 0;
        while let Some(row) = rows.next()? {
            if ids.len() < Self::WORD_LIMIT {
                ids.push(row.get(0)?);
            }
            count += 1;
        }
        // On the unfiltered screen, stop at the page boundary and count
        // using the table sizes. Evaluate nontrivial filters just once.
        let total = if query.is_empty() {
            tx.query_row(
                "SELECT (SELECT count(*) FROM works) - (SELECT count(*) FROM trash)",
                [],
                |row| row.get::<_, i64>(0),
            )?
        } else {
            count
        };
        let total = usize::try_from(total).map_err(|_| StorageError::InvalidField("word count"))?;
        if ids.is_empty() {
            return Ok((total, Vec::new()));
        }
        let placeholders = std::iter::repeat_n("?", ids.len())
            .collect::<Vec<_>>()
            .join(",");
        let works = read_records(
            &tx,
            &format!("WHERE w.id IN ({placeholders})"),
            &crate::sort::order(request.sort, true),
            params_from_iter(ids),
        )?;
        Ok((total, works))
    }
}
