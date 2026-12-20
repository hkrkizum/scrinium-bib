use reference_application::{
    BrowsePage, ReferenceSearch, SearchFilter, SearchPage, SearchRequest, SearchSort, TrashEntry,
};
use reference_domain::{LabelId, Reference, ReferenceId};
use rusqlite::{Transaction, params, params_from_iter};

use crate::{Result, SqliteStore, index, read_records};

enum Scope {
    Active(Option<LabelId>),
    Trash,
}

// Only fixed column names from the enum enter SQL. A bound FTS phrase
// narrows the candidates, then a literal comparison verifies the full term.
fn predicate(
    tx: &Transaction<'_>,
    filter: SearchFilter<'_>,
    version: &mut Option<i64>,
) -> Result<(String, String)> {
    let (column, term) = match filter {
        SearchFilter::TitleContains("") => return Ok(("?1 = ''".into(), String::new())),
        SearchFilter::TitleContains(s) => ("title", index::normalized(s)),
        SearchFilter::AuthorContains(s) => ("authors", index::author(s)),
        SearchFilter::ContainerContains(s) => ("container", index::normalized(s)),
        SearchFilter::AbstractContains(s) => ("summary", index::normalized(s)),
        SearchFilter::Doi(s) => ("doi", index::doi(s)),
        SearchFilter::Pmid(s) => ("pmid", index::trimmed(s)),
        SearchFilter::Year(year) => {
            return Ok(("CAST(w.year AS TEXT) = ?1".into(), index::trimmed(year)));
        }
        SearchFilter::CitationKey(key) => {
            return Ok(("w.citation_key = ?1".into(), key.to_owned()));
        }
        SearchFilter::TagContains(s) => {
            // Read live tag names so a rename never rewrites every linked work.
            return Ok((
                "?1 <> '' AND w.id IN (SELECT work_id FROM work_labels WHERE label_id IN (
                SELECT id FROM labels WHERE kind = 'tag' AND instr(search_text(name), ?1) > 0
            ))"
                .into(),
                index::normalized(s),
            ));
        }
    };
    if term.is_empty() {
        return Ok(("?1 <> ''".into(), term));
    }
    *version = Some(index::sync(tx, *version)?);
    let check = if matches!(filter, SearchFilter::Doi(_) | SearchFilter::Pmid(_)) {
        format!("{column} = ?1")
    } else {
        format!("instr({column}, ?1) > 0")
    };
    let candidate = if term.chars().nth(2).is_none() || term.contains('\0') {
        String::new()
    } else {
        format!(r#"{column} MATCH ('"' || replace(?1, '"', '""') || '"') AND "#)
    };
    Ok((
        format!("w.id IN (SELECT rowid FROM temp.search_index WHERE {candidate}{check})"),
        term,
    ))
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
        let (predicate, term) = predicate(&tx, request.filter, &mut indexed_version)?;
        let order = match request.sort {
            SearchSort::Registration => "w.id",
            SearchSort::Title => "w.title, w.id",
            SearchSort::YearDescending => "w.year DESC NULLS LAST, w.id",
        };
        // The search index covers both scopes. A move only changes membership,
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
        let version = index::sync(&tx, None)?;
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
