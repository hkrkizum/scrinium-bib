use reference_application::{
    BrowsePage, ReferenceSearch, SearchFilter, SearchPage, SearchRequest, SearchSort, TrashEntry,
};
use reference_domain::{LabelId, Reference, ReferenceId};
use rusqlite::{Transaction, params, params_from_iter};

use crate::{Result, SqliteStore, index, read_records};

use reference_application::{ListScope as Scope, PdfFilter};

// The work_id index allows an early exit on the first resolved reference.
pub(super) const HAS_PDF: &str =
    "EXISTS (SELECT 1 FROM attachments a WHERE a.work_id=w.id AND a.path IS NOT NULL)";

// A common phrase can match every record. Detect overflow before verifying
// literals: dropping a false positive can never turn a truncated set into a page.
const MAX_PROBE: usize = 2048;

// Two overlapping trigrams avoid intersecting posting lists for an entire
// sentence. Endings often distinguish records sharing a common prefix.
fn probe_suffix(term: &str) -> &str {
    if term.chars().nth(6).is_none() {
        return term;
    }
    term.char_indices()
        .rev()
        .nth(3)
        .map_or(term, |(i, _)| &term[i..])
}

pub(super) fn phrase_ids(tx: &Transaction<'_>, column: &str, term: &str) -> Result<Option<String>> {
    if term.chars().nth(2).is_none() || term.contains('\0') {
        return Ok(None);
    }
    // Bound and verify the probe once on this read snapshot. Bind the small
    // result as a single JSON parameter for both count and ordered page queries.
    // An empty array is a completed search. NULL requests a full literal scan.
    let sql = format!(
        r#"WITH hits(id) AS MATERIALIZED (
               SELECT rowid FROM search_fts
               WHERE {column} MATCH ('"' || replace(?2, '"', '""') || '"')
               LIMIT {MAX_PROBE} + 1
           )
           SELECT CASE WHEN (SELECT count(*) FROM hits) <= {MAX_PROBE} THEN (
               SELECT json_group_array(id) FROM search_index
               WHERE id IN (SELECT id FROM hits) AND instr({column}, ?1) > 0
           ) END"#
    );
    let mut query = tx.prepare_cached(&sql)?;
    let suffix = probe_suffix(term);
    let ids: Option<String> = query.query_row([term, suffix], |r| r.get(0))?;
    if ids.is_none() && suffix.len() != term.len() {
        // A common ending can still belong to a highly selective phrase.
        return Ok(query.query_row([term, term], |r| r.get(0))?);
    }
    Ok(ids)
}

// Only fixed column names from the enum enter SQL. A bound FTS phrase
// narrows the candidates, then a literal comparison verifies the full term.
fn candidates(tx: &Transaction<'_>, filter: SearchFilter<'_>) -> Result<(String, String)> {
    let (column, term) = match filter {
        SearchFilter::Advanced(text) => {
            index::sync(tx)?;
            return crate::advanced::candidates(tx, text);
        }
        SearchFilter::TitleContains("") => {
            return Ok(("SELECT id FROM works WHERE ?1 = ''".into(), String::new()));
        }
        SearchFilter::TitleContains(s) => ("title", index::normalized(s)),
        SearchFilter::AuthorContains(s) => ("authors", index::author(s)),
        SearchFilter::ContainerContains(s) => ("container", index::normalized(s)),
        SearchFilter::AbstractContains(s) => ("summary", index::normalized(s)),
        SearchFilter::Doi(s) => ("doi", index::doi(s)),
        SearchFilter::Pmid(s) => ("pmid", index::trimmed(s)),
        SearchFilter::Year(year) => {
            return Ok((
                "SELECT id FROM works WHERE CAST(year AS TEXT) = ?1".into(),
                index::trimmed(year),
            ));
        }
        SearchFilter::CitationKey(key) => {
            return Ok((
                "SELECT id FROM works WHERE citation_key = ?1".into(),
                key.to_owned(),
            ));
        }
        SearchFilter::TagContains(s) => {
            // Read live tag names so a rename never rewrites every linked work.
            return Ok((
                "SELECT DISTINCT work_id AS id FROM work_labels WHERE ?1 <> '' AND label_id IN (
                SELECT id FROM labels WHERE kind = 'tag' AND instr(search_text(name), ?1) > 0
            )"
                .into(),
                index::normalized(s),
            ));
        }
    };
    if term.is_empty() {
        return Ok(("SELECT id FROM works WHERE ?1 <> ''".into(), term));
    }
    index::sync(tx)?;
    // Identifiers have their own covering indexes for normalized equality.
    if matches!(filter, SearchFilter::Doi(_) | SearchFilter::Pmid(_)) {
        return Ok((
            format!("SELECT id FROM search_index WHERE {column} = ?1"),
            term,
        ));
    }
    if let Some(ids) = phrase_ids(tx, column, &term)? {
        return Ok(("SELECT value AS id FROM json_each(?1)".into(), ids));
    }
    Ok((
        format!("SELECT id FROM search_index WHERE instr({column}, ?1) > 0"),
        term,
    ))
}

pub(super) struct Matched {
    pub order: String,
    pub matches: String,
    pub ordered: String,
    pub term: String,
    pub label_id: Option<i64>,
}

impl Matched {
    // ORDER BY rowid can force a scan of all abstracts instead of search_titles
    // or a temporary sort of a year range. The grid and all-or-nothing batches
    // can reorder IDs in place. Pages still need ORDER BY before OFFSET.
    pub(super) fn list_sql(&self, request: SearchRequest<'_>) -> (String, bool) {
        if request.sort == SearchSort::Registration
            && matches!(request.filter, SearchFilter::TitleContains(s) | SearchFilter::Advanced(s) if !s.is_empty())
        {
            (format!("{} LIMIT ?3", self.ordered), true)
        } else {
            (
                format!("{} ORDER BY {} LIMIT ?3", self.ordered, self.order),
                false,
            )
        }
    }
}

pub(super) fn matched(
    tx: &Transaction<'_>,
    request: SearchRequest<'_>,
    scope: Scope,
    pdf: PdfFilter,
) -> Result<Matched> {
    let (candidates, term) = candidates(tx, request.filter)?;
    let unfiltered = request.filter == SearchFilter::TitleContains("");
    let projection = if unfiltered && matches!(scope, Scope::Active(None)) && pdf == PdfFilter::All
    {
        crate::sort::projection(tx, request.sort)?
    } else {
        None
    };
    let (source, order) = match projection {
        Some(plan) => plan,
        None => (
            crate::sort::source(tx, request.sort)?,
            crate::sort::order(request.sort, false),
        ),
    };
    // The search index covers both scopes. A move only changes membership,
    // so restoration never needs to reinsert an older ID into the index.
    let (visibility, label_id) = match scope {
        Scope::Active(label) => {
            let visible = if tx.prepare("SELECT 1 FROM trash LIMIT 1")?.exists([])? {
                "w.id NOT IN (SELECT work_id FROM trash)"
            } else {
                "1"
            };
            (visible, label.map(|id| id.0))
        }
        Scope::Trash => ("w.id IN (SELECT work_id FROM trash)", None),
    };
    let mut matches = match (label_id, unfiltered) {
        // The label index already contains unique, ordered work IDs.
        (Some(_), true) => format!(
            "FROM (SELECT work_id AS id FROM work_labels WHERE label_id = ?2) w WHERE {visibility}"
        ),
        (Some(_), false) => format!(
            "FROM ({candidates}) w WHERE {visibility}
                 AND w.id IN (SELECT work_id FROM work_labels WHERE label_id = ?2)"
        ),
        (None, true) => format!("FROM {source} w WHERE {visibility} AND ?1 = '' AND ?2 IS NULL"),
        (None, false) => format!("FROM ({candidates}) w WHERE {visibility} AND ?2 IS NULL"),
    };

    if pdf != PdfFilter::All {
        matches.push_str(if pdf == PdfFilter::With {
            " AND "
        } else {
            " AND NOT "
        });
        matches.push_str(HAS_PDF);
    }

    // For a whole-library sort, walk the covering index in display order.
    // A filtered result may provide only IDs, so join back for its sort key.
    let ids = format!("SELECT w.id {matches}");
    let ordered = if request.sort == SearchSort::Registration || (unfiltered && label_id.is_none())
    {
        ids
    } else {
        format!("SELECT w.id FROM {source} w WHERE w.id IN ({ids})")
    };
    Ok(Matched {
        ordered,
        order,
        matches,
        term,
        label_id,
    })
}

impl SqliteStore {
    /// Return a cross-thread cancellation callback for the current SQLite
    /// operation. Synchronize with the worker before calling it so it can
    /// never interrupt a later operation on this connection.
    pub fn interrupt_handle(&self) -> impl Fn() + Send + 'static + use<> {
        let handle = self.db.get_interrupt_handle();
        move || handle.interrupt()
    }

    // Keep the count, works and optional classification data on one snapshot.
    fn with_page<T>(
        &mut self,
        request: SearchRequest<'_>,
        scope: Scope,
        finish: impl FnOnce(&Transaction<'_>, SearchPage) -> Result<T>,
    ) -> Result<T> {
        let tx = self.db.transaction()?;
        let Matched {
            ordered,
            order,
            matches,
            term,
            label_id,
        } = matched(&tx, request, scope, PdfFilter::All)?;
        let unfiltered = request.filter == SearchFilter::TitleContains("");
        let total: i64 = if unfiltered && label_id.is_none() {
            let count = match scope {
                Scope::Active(_) => {
                    "SELECT (SELECT count(*) FROM works) - (SELECT count(*) FROM trash)"
                }
                Scope::Trash => "SELECT count(*) FROM trash",
            };
            tx.query_row(count, [], |row| row.get(0))?
        } else {
            tx.query_row(
                &format!("SELECT count(*) {matches}"),
                params![term, label_id],
                |row| row.get(0),
            )?
        };
        // Apply the range before joining authors so a page cannot split a work.
        let records = if i64::from(request.offset) >= total || request.limit == 0 {
            Vec::new()
        } else {
            read_records(
                &tx,
                &format!("WHERE w.id IN ({ordered} ORDER BY {order} LIMIT ?3 OFFSET ?4)"),
                &crate::sort::order(request.sort, true),
                params![term, label_id, request.limit, request.offset],
            )?
        };
        let result = finish(
            &tx,
            SearchPage {
                generation: request.generation,
                total: total as u64,
                records,
            },
        )?;
        tx.commit()?;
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
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        crate::check_schema(&tx, false)?;
        index::rebuild(&tx)?;
        tx.commit()?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrase_probe_uses_a_short_unicode_suffix() {
        assert_eq!(probe_suffix("abc"), "abc");
        assert_eq!(probe_suffix("record 000003"), "0003");
        assert_eq!(probe_suffix("phq-9"), "phq-9");
        assert_eq!(
            probe_suffix("title \u{65e5}\u{672c}\u{8a9e}\""),
            "\u{65e5}\u{672c}\u{8a9e}\""
        );
    }

    #[test]
    fn selective_advanced_terms_reuse_verified_ids_after_a_dense_suffix() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = SqliteStore::open(dir.path().join("library"))?;
        let tx = store.db.transaction()?;
        tx.execute_batch(
            "WITH RECURSIVE seq(n) AS (
                SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<2050
             )
             INSERT INTO works(citation_key,kind,title)
                SELECT 'k'||n, 'report', CASE WHEN n=2050 THEN 'Rare suffix'
                                       ELSE 'Other suffix' END FROM seq;
             INSERT INTO work_details(work_id,abstract_text) VALUES(1,'Other record 0003');",
        )?;
        let (sql, args) = candidates(
            &tx,
            SearchFilter::Advanced(r#"title:"rare suffix" OR abstract:"missing record 0003""#),
        )?;
        let ids = tx
            .prepare(&sql)?
            .query_map([&args], |r| r.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        assert_eq!(ids, [2050]);
        assert!(
            !sql.contains("search_index") && !sql.contains("search_fts"),
            "{sql}"
        );
        Ok(())
    }

    #[test]
    fn count_and_page_reuse_the_verified_phrase_probe() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = SqliteStore::open(dir.path().join("library"))?;
        let tx = store.db.transaction()?;
        tx.execute_batch(
            "INSERT INTO works(citation_key,kind,title,year)
                VALUES('a','report','Sparse result',2024), ('b','report','Other',2023);
             INSERT INTO work_details(work_id,abstract_text) VALUES(2,'Read carefully');",
        )?;
        for (filter, expected) in [
            (SearchFilter::TitleContains("SPARSE"), vec![1]),
            (SearchFilter::AbstractContains("fully"), vec![2]),
            (SearchFilter::ContainerContains("absent"), vec![]),
        ] {
            let (sql, values) = candidates(&tx, filter)?;
            let plan = tx
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
                .query_map([&values], |r| r.get::<_, String>(3))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert!(
                plan.iter()
                    .all(|line| !line.contains("search_fts") && !line.contains("search_index")),
                "{plan:?}"
            );
            let ids = tx
                .prepare(&sql)?
                .query_map([&values], |r| r.get::<_, i64>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert_eq!(ids, expected);
        }
        Ok(())
    }

    #[test]
    fn identifiers_use_the_exact_index_without_a_phrase_probe() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = SqliteStore::open(dir.path().join("library"))?;
        let tx = store.db.transaction()?;
        for (filter, index) in [
            (
                SearchFilter::Doi("https://doi.org/10.1234/test"),
                "search_doi_idx",
            ),
            (SearchFilter::Pmid("123456"), "search_pmid_idx"),
        ] {
            let (sql, term) = candidates(&tx, filter)?;
            let plan = tx
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
                .query_map([term], |row| row.get::<_, String>(3))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert!(
                plan.iter().all(|line| !line.contains("search_fts")),
                "{plan:?}"
            );
            assert!(plan.iter().any(|line| line.contains(index)), "{plan:?}");
        }
        Ok(())
    }

    #[test]
    fn range_scoped_alternatives_use_the_covering_year_index() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = SqliteStore::open(dir.path().join("library"))?;
        let tx = store.db.transaction()?;
        for text in [
            "year:2000..2005 AND (title:study OR tag:sample)",
            "(author:example OR collection:recent) AND year:2024",
        ] {
            let (sql, term) = candidates(&tx, SearchFilter::Advanced(text))?;
            let plan = tx
                .prepare(&format!("EXPLAIN QUERY PLAN {sql} ORDER BY w.id"))?
                .query_map([term], |row| row.get::<_, String>(3))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert!(
                plan.iter()
                    .any(|line| line.contains("COVERING INDEX search_sort_year")),
                "{plan:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn title_and_combined_lists_read_covering_indexes_without_temporary_sorts() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = SqliteStore::open(dir.path().join("library"))?;
        let tx = store.db.transaction()?;
        for (filter, index) in [
            (
                SearchFilter::TitleContains("ab"),
                "COVERING INDEX search_titles",
            ),
            (
                SearchFilter::Advanced("year:2000..2005 AND (title:study OR tag:sample)"),
                "COVERING INDEX search_sort_year",
            ),
        ] {
            let request = SearchRequest {
                sort: SearchSort::Registration,
                filter,
                generation: 1,
                offset: 0,
                limit: 50,
            };
            let plan = matched(&tx, request, Scope::Active(None), PdfFilter::All)?;
            let (sql, _) = plan.list_sql(request);
            let operations = tx
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
                .query_map(params![plan.term, plan.label_id, -1], |row| {
                    row.get::<_, String>(3)
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert!(
                operations.iter().any(|op| op.contains(index)),
                "{operations:?}"
            );
            assert!(
                operations.iter().all(|op| !op.contains("TEMP B-TREE")),
                "{operations:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn grid_order_and_pdf_filter_do_not_materialize_or_sort_the_library() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = SqliteStore::open(dir.path().join("library"))?;
        let tx = store.db.transaction()?;
        for (sort, pdf) in [
            (SearchSort::YearDescending, PdfFilter::All),
            (SearchSort::Title, PdfFilter::All),
            (SearchSort::YearDescending, PdfFilter::With),
            (SearchSort::Title, PdfFilter::Without),
        ] {
            let request = SearchRequest {
                sort,
                filter: SearchFilter::TitleContains(""),
                generation: 1,
                offset: 0,
                limit: 50,
            };
            let plan = matched(&tx, request, Scope::Active(None), pdf)?;
            let ordered = plan.ordered;
            let sql = format!("EXPLAIN QUERY PLAN {ordered} ORDER BY {}", plan.order);
            let operations = tx
                .prepare(&sql)?
                .query_map(params![plan.term, plan.label_id], |row| {
                    row.get::<_, String>(3)
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert!(
                operations
                    .iter()
                    .all(|step| !step.contains("TEMP B-TREE") && !step.contains("LIST SUBQUERY")),
                "{operations:?}"
            );
            assert!(
                operations
                    .iter()
                    .any(|step| step.contains("COVERING INDEX")),
                "{operations:?}"
            );
            if pdf != PdfFilter::All {
                assert!(
                    operations.iter().any(|step| step.starts_with("SEARCH a ")
                        && step.contains("INDEX")
                        && step.contains("work_id=")),
                    "{operations:?}"
                );
            }
        }
        Ok(())
    }
}
