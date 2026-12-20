use reference_application::{
    BrowsePage, ReferenceSearch, SearchFilter, SearchPage, SearchRequest, SearchSort, TrashEntry,
};
use reference_domain::{LabelId, Reference, ReferenceId};
use rusqlite::{Transaction, params, params_from_iter};
use unicode_normalization::UnicodeNormalization;

use crate::{Result, SqliteStore, read_records};

enum Scope {
    Active(Option<LabelId>),
    Trash,
}

impl SqliteStore {
    // Keep the count, works and optional classification data on one snapshot.
    fn with_page<T>(
        &mut self,
        request: SearchRequest<'_>,
        scope: Scope,
        finish: impl FnOnce(&Transaction<'_>, SearchPage) -> Result<T>,
    ) -> Result<T> {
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
        // The title index covers both scopes. A move only changes membership,
        // so restoration never needs to reinsert an older ID into the index.
        let (visibility, label_id) = match scope {
            Scope::Active(label) => (
                "w.id NOT IN (SELECT work_id FROM trash)",
                label.map(|id| id.0),
            ),
            Scope::Trash => ("w.id IN (SELECT work_id FROM trash)", None),
        };
        let label_filter = if label_id.is_some() {
            "w.id IN (SELECT work_id FROM work_labels WHERE label_id = ?2)"
        } else {
            "?2 IS NULL"
        };
        let matches = format!("FROM works w WHERE {predicate} AND {visibility} AND {label_filter}");
        let total: i64 = tx.query_row(
            &format!("SELECT count(*) {matches}"),
            params![term, label_id],
            |row| row.get(0),
        )?;
        // Apply the range before joining authors so a page cannot split a work.
        let filter = format!(
            "WHERE w.id IN (
                SELECT w.id {matches}
                ORDER BY {order} LIMIT ?3 OFFSET ?4
             )"
        );
        let records = read_records(
            &tx,
            &filter,
            order,
            params![term, label_id, request.limit, request.offset],
        )?;
        let result = finish(
            &tx,
            SearchPage {
                generation: request.generation,
                total: total as u64,
                records,
            },
        )?;
        tx.commit()?;
        self.indexed_version = indexed_version;
        Ok(result)
    }
}

fn memberships(tx: &Transaction<'_>, works: &[Reference]) -> Result<Vec<(ReferenceId, LabelId)>> {
    let mut links = Vec::new();
    // Keep even large API requests below SQLite's bound parameter limit.
    for chunk in works.chunks(500) {
        let placeholders = std::iter::repeat_n("?", chunk.len())
            .collect::<Vec<_>>()
            .join(",");
        let mut query = tx.prepare(&format!(
            "SELECT work_id, label_id FROM work_labels
             WHERE work_id IN ({placeholders}) ORDER BY work_id, label_id"
        ))?;
        let ids = params_from_iter(chunk.iter().map(|work| work.id.0));
        for row in query.query_map(ids, |row| {
            Ok((ReferenceId(row.get(0)?), LabelId(row.get(1)?)))
        })? {
            links.push(row?);
        }
    }
    Ok(links)
}

impl ReferenceSearch for SqliteStore {
    fn search(&mut self, request: SearchRequest<'_>) -> Result<SearchPage> {
        self.with_page(request, Scope::Active(None), |_, page| Ok(page))
    }

    fn browse(&mut self, request: SearchRequest<'_>, label: Option<LabelId>) -> Result<BrowsePage> {
        self.with_page(request, Scope::Active(label), |tx, page| {
            browse_page(tx, page, Vec::new())
        })
    }

    fn browse_trash(&mut self, request: SearchRequest<'_>) -> Result<BrowsePage> {
        self.with_page(request, Scope::Trash, |tx, page| {
            let mut query = tx.prepare("SELECT id FROM trash WHERE work_id = ?1")?;
            let mut entries = Vec::with_capacity(page.records.len());
            for record in &page.records {
                entries.push(TrashEntry {
                    id: query.query_row([record.id.0], |row| row.get(0))?,
                    work_id: record.id,
                });
            }
            browse_page(tx, page, entries)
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

fn browse_page(
    tx: &Transaction<'_>,
    page: SearchPage,
    trash_entries: Vec<TrashEntry>,
) -> Result<BrowsePage> {
    Ok(BrowsePage {
        labels: crate::labels::read_labels(tx)?,
        memberships: memberships(tx, &page.records)?,
        trash_entries,
        page,
    })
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
