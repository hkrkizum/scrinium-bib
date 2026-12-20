use reference_application::{ReferenceSearch, SearchFilter, SearchPage, SearchRequest, SearchSort};
use rusqlite::{Transaction, params};
use unicode_normalization::UnicodeNormalization;

use crate::{Result, SqliteStore, read_records};

impl ReferenceSearch for SqliteStore {
    fn search(&mut self, request: SearchRequest<'_>) -> Result<SearchPage> {
        let tx = self.db.transaction()?;
        let mut indexed_version = self.indexed_version;
        let (predicate, term) = match request.filter {
            SearchFilter::TitleContains("") => ("?1 = ''", String::new()),
            SearchFilter::TitleContains(term) => {
                indexed_version = Some(sync_titles(&tx, indexed_version)?);
                let term = normalized(term);
                (title_predicate(&term), term)
            }
            SearchFilter::CitationKey(key) => ("w.citation_key = ?1", key.to_owned()),
        };
        let order = match request.sort {
            SearchSort::Registration => "w.id",
            SearchSort::Title => "w.title, w.id",
            SearchSort::YearDescending => "w.year DESC NULLS LAST, w.id",
        };
        let total: i64 = tx.query_row(
            &format!("SELECT count(*) FROM works w WHERE {predicate}"),
            [&term],
            |row| row.get(0),
        )?;
        // Apply the range before joining authors so a page cannot split a work.
        let filter = format!(
            "WHERE w.id IN (
                SELECT w.id FROM works w WHERE {predicate}
                ORDER BY {order} LIMIT ?2 OFFSET ?3
             )"
        );
        let records = read_records(
            &tx,
            &filter,
            order,
            params![term, request.limit, request.offset],
        )?;
        tx.commit()?;
        self.indexed_version = indexed_version;
        Ok(SearchPage {
            generation: request.generation,
            total: total as u64,
            records,
        })
    }

    fn rebuild_search_index(&mut self) -> Result<()> {
        let tx = self.db.transaction()?;
        let version = sync_titles(&tx, None)?;
        tx.commit()?;
        self.indexed_version = Some(version);
        Ok(())
    }
}

fn normalized(text: &str) -> String {
    text.nfkc().flat_map(char::to_lowercase).collect()
}

fn title_predicate(term: &str) -> &'static str {
    if term.chars().nth(2).is_none() || term.contains('\0') {
        return "w.id IN (SELECT rowid FROM temp.title_index WHERE instr(title, ?1) > 0)";
    }
    // Quote the term as a single FTS phrase. Check candidates literally because
    // the trigram tokenizer can skip embedded NULs in the stored text.
    r#"w.id IN (
        SELECT rowid FROM temp.title_index
        WHERE title_index MATCH ('"' || replace(?1, '"', '""') || '"')
          AND instr(title, ?1) > 0
    )"#
}

/// Update only existing rows. Inserting a new row here could skip earlier
/// registrations when the next search picks up after the highest indexed ID.
pub(super) fn update_title(tx: &Transaction<'_>, id: i64, title: &str) -> Result<()> {
    tx.execute(
        "UPDATE temp.title_index SET title = ?1 WHERE rowid = ?2",
        (normalized(title), id),
    )?;
    Ok(())
}

fn sync_titles(tx: &Transaction<'_>, indexed_version: Option<i64>) -> Result<i64> {
    // Read the version in the same transaction as the rows. Only commits
    // from other connections change it, and those can edit any existing ID.
    let version = tx.pragma_query_value(Some("main"), "data_version", |row| row.get(0))?;
    if indexed_version != Some(version) {
        tx.execute_batch(
            "DROP TABLE IF EXISTS temp.title_index;
             CREATE VIRTUAL TABLE temp.title_index
             USING fts5(title, tokenize='trigram case_sensitive 1')",
        )?;
    }
    let mut pending = tx.prepare(
        "SELECT id, title FROM works
         WHERE id > coalesce((SELECT rowid FROM temp.title_index ORDER BY rowid DESC LIMIT 1), 0)
         ORDER BY id",
    )?;
    let mut insert = tx.prepare("INSERT INTO temp.title_index(rowid, title) VALUES (?1, ?2)")?;
    let mut rows = pending.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let title: String = row.get(1)?;
        insert.execute((id, normalized(&title)))?;
    }
    Ok(version)
}
