//! Only closed enum variants select SQL expressions. Each expression yields
//! one scalar per work without multiplying authors, labels or attachments.
use crate::{Result, index};
use reference_application::{SearchSort, SortColumn, SortDirection};
use reference_domain::ReferenceKind;
use rusqlite::{Connection, Transaction, functions::FunctionFlags};

// Numeric groups compare by significant digit count, then by digits. No integer
// conversion, even for a long article number or a compound page range.
fn natural(text: &str) -> Option<String> {
    if !text.is_empty() && text.bytes().all(|c| c.is_ascii_digit()) {
        let digits = text.trim_start_matches('0');
        return Some(format!("0{:020}{digits}", digits.len()));
    }
    let value = index::trimmed(text);
    if value.is_empty() {
        return None;
    }
    let mut key = String::new();
    let mut rest = value.as_str();
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        key.push_str(&rest[..start]);
        let run = &rest[start..];
        let end = run.find(|c: char| !c.is_ascii_digit()).unwrap_or(run.len());
        let digits = run[..end].trim_start_matches('0');
        key.push_str(&format!("0{:020}{digits}", digits.len()));
        rest = &run[end..];
    }
    key.push_str(rest);
    Some(key)
}

pub(super) fn register(db: &Connection, flags: FunctionFlags) -> Result<()> {
    db.create_scalar_function("sort_number", 1, flags, |ctx| {
        Ok(ctx.get_raw(0).as_str_or_null()?.and_then(natural))
    })?;
    db.create_scalar_function("sort_kind", 1, flags, |ctx| {
        Ok(ReferenceKind::from_code(ctx.get_raw(0).as_str()?).map(ReferenceKind::name_ja))
    })?;
    Ok(())
}

const DOI: &str = "nullif(trim(doi,char(9,10,11,12,13,32)),'')";
const TITLE: &str = "nullif(trim(title,char(9,10,11,12,13,32)),'')";
const LEAD: &str = "nullif(substr(authors,1,instr(authors||char(10),char(10))-1),'')";
const PUBLICATION: &str = "nullif(trim(container,char(9,10,11,12,13,32)),'')";
pub(super) const PDF: &str = "(SELECT max(CASE WHEN path IS NULL THEN 1
    WHEN role='main' THEN 4 WHEN role='supplement' THEN 3 ELSE 2 END)
    FROM attachments WHERE work_id=w.id)";

// Optional indexes leave older libraries readable without forcing a rebuild
// of their entire full-text index. Dropping search_index also drops these.
pub(super) fn ensure_indexes(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(&format!(
        "CREATE INDEX IF NOT EXISTS search_sort_normal_title ON search_index({TITLE},id);
         CREATE INDEX IF NOT EXISTS search_sort_id_year ON works(id,year);
         CREATE INDEX IF NOT EXISTS search_sort_compact ON search_index(id,{LEAD},{TITLE});
         CREATE INDEX IF NOT EXISTS search_sort_lead ON search_index({LEAD},id);
         CREATE INDEX IF NOT EXISTS search_sort_publication ON search_index({PUBLICATION},id);
         CREATE INDEX IF NOT EXISTS search_sort_year_asc ON works(year,id);
         CREATE INDEX IF NOT EXISTS search_sort_doi ON works({DOI},id);
         CREATE INDEX IF NOT EXISTS search_sort_doi_desc ON works({DOI} DESC,id);
         CREATE INDEX IF NOT EXISTS search_sort_title_desc ON search_index({TITLE} DESC,id);
         CREATE INDEX IF NOT EXISTS search_sort_lead_desc ON search_index({LEAD} DESC,id);
         CREATE INDEX IF NOT EXISTS search_sort_publication_desc ON search_index({PUBLICATION} DESC,id);"
    ))?;
    Ok(())
}

pub(super) fn source(tx: &Transaction<'_>, sort: SearchSort) -> Result<&'static str> {
    use reference_application::SortColumn::*;
    if !matches!(sort, SearchSort::Column(..) | SearchSort::Multiple(_)) {
        return Ok("works");
    }
    let rules = sort.rules();
    if !rules
        .iter()
        .any(|(column, _)| matches!(column, Lead | Publication | Title))
    {
        return Ok("works");
    }
    index::sync(tx)?;
    if !rules
        .iter()
        .any(|(column, _)| matches!(column, Year | Key | Type | Doi))
    {
        return Ok("search_index");
    }
    // Fetch all normalized fields with one join. Keep the original DOI from
    // works, not the stripped and lowercased identifier used by exact search.
    Ok(
        "(SELECT r.id, r.year, r.kind, r.citation_key, r.doi, s.title, s.authors, s.container
         FROM works r JOIN search_index s ON s.id=r.id)",
    )
}

pub(super) fn order(sort: SearchSort, outer: bool) -> String {
    match sort {
        SearchSort::Registration => return "w.id".into(),
        SearchSort::Title => return "w.title, w.id".into(),
        SearchSort::YearDescending => return "w.year DESC NULLS LAST, w.id".into(),
        SearchSort::Column(..) | SearchSort::Multiple(_) => {}
    }
    let mut sql = String::new();
    for (column, direction) in sort.rules() {
        sql.push_str(&directed(&expression(column, outer), direction));
        sql.push_str(", ");
    }
    sql.push_str("w.id");
    sql
}

fn expression(column: SortColumn, outer: bool) -> String {
    use reference_application::SortColumn::*;
    // Full records come from works after the page range has been applied.
    let indexed = |key: &str| {
        if outer {
            format!("(SELECT {key} FROM search_index WHERE id=w.id)")
        } else {
            key.to_owned()
        }
    };
    match column {
        Lead => indexed(LEAD),
        Publication => indexed(PUBLICATION),
        Title => indexed(TITLE),
        Pdf => PDF.into(),
        Year => "w.year".into(),
        Type => "sort_kind(w.kind)".into(),
        Volume | Issue | Pages => format!(
            "(SELECT sort_number(value) FROM work_metadata WHERE work_id=w.id
              AND author IS NULL AND name='{}' ORDER BY position LIMIT 1)",
            column.field()
        ),
        Tag => "(SELECT group_concat(t.name,char(0) ORDER BY t.name)
                 FROM work_labels wl JOIN labels t ON t.id=wl.label_id
                 WHERE wl.work_id=w.id AND t.kind='tag')"
            .into(),
        Key => "w.citation_key".into(),
        Doi => DOI.into(),
        Pmid => "(SELECT sort_number(pmid) FROM work_details WHERE work_id=w.id)".into(),
    }
}

fn directed(key: &str, direction: SortDirection) -> String {
    let direction = match direction {
        SortDirection::Ascending => "ASC",
        SortDirection::Descending => "DESC",
    };
    format!("{key} {direction} NULLS LAST")
}

// Read-only exports use a single query. Small lists cost less to sort
// directly; the threshold probe stops after the first 2048 entries.
fn cacheable(tx: &Transaction<'_>) -> Result<bool> {
    Ok(!tx.is_readonly(rusqlite::MAIN_DB)?
        && tx
            .prepare("SELECT 1 FROM works LIMIT 1 OFFSET 2047")?
            .exists([])?)
}

// A connection can retain only one expensive column or one combined order.
// The transaction has already acquired a main-database read snapshot.
// data_version covers other connections, total_changes covers this one.
fn refresh_version(tx: &Transaction<'_>, key: &str) -> Result<Option<i64>> {
    tx.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS grid_sort_epoch (
            field TEXT, version INTEGER, writes INTEGER
        )",
    )?;
    let version: i64 = tx.pragma_query_value(Some("main"), "data_version", |r| r.get(0))?;
    let current = tx
        .prepare(
            "SELECT 1 FROM temp.grid_sort_epoch
             WHERE field=?1 AND version=?2 AND writes=total_changes()",
        )?
        .exists(rusqlite::params![key, version])?;
    Ok((!current).then_some(version))
}

fn remember(tx: &Transaction<'_>, key: &str, version: i64) -> Result<()> {
    tx.execute("DELETE FROM temp.grid_sort_epoch", [])?;
    // Account for this last insert itself. A later rollback can at worst
    // expire the projection, since total_changes never runs backwards.
    tx.execute(
        "INSERT INTO temp.grid_sort_epoch VALUES(?1,?2,total_changes()+1)",
        rusqlite::params![key, version],
    )?;
    Ok(())
}

// Only whole-library scans can amortize preparation. Never put sort_number or
// sort_kind in a persistent schema: ordinary SQLite writers lack those functions.
pub(super) fn projection(
    tx: &Transaction<'_>,
    sort: SearchSort,
) -> Result<Option<(&'static str, String)>> {
    use reference_application::SortColumn::*;
    if matches!(sort, SearchSort::Multiple(_)) && cacheable(tx)? {
        // Sync normalized fields before checking the epoch. An exact match
        // includes all directions, priority and the final ID tie breaker.
        let from = source(tx, sort)?;
        let by = order(sort, false);
        if let Some(version) = refresh_version(tx, &by)? {
            // A common bibliography order otherwise repeatedly reads the wide
            // works and search rows (including abstracts) in author order.
            // Read both covering indexes in ID order for good locality.
            // Without a year column we only need the search table.
            let rules = sort.rules();
            let narrow = rules.iter().any(|(c, _)| *c == Year)
                && rules.iter().all(|(c, _)| matches!(c, Lead | Title | Year))
                && tx
                    .prepare(
                        "SELECT count(*) FROM sqlite_schema WHERE type='index'
                     AND name IN ('search_sort_compact','search_sort_id_year')
                     HAVING count(*)=2",
                    )?
                    .exists([])?;
            let query = if narrow {
                let qualified = by.replace(TITLE, &TITLE.replace("title", "s.title"));
                format!(
                    "SELECT w.id FROM search_index s INDEXED BY search_sort_compact
                    CROSS JOIN works w INDEXED BY search_sort_id_year ON w.id=s.id
                    ORDER BY {qualified}"
                )
            } else {
                format!("SELECT w.id FROM {from} w ORDER BY {by}")
            };
            // CREATE TABLE AS assigns rowids in SELECT order. Cache only that
            // rank and the ID, not copies of titles, authors or tag lists.
            tx.execute_batch(&format!(
                "DROP TABLE IF EXISTS temp.grid_sort_keys;
                 CREATE TEMP TABLE grid_sort_keys AS {query};"
            ))?;
            remember(tx, &by, version)?;
        }
        return Ok(Some(("temp.grid_sort_keys", "w.rowid".into())));
    }
    let SearchSort::Column(column, direction) = sort else {
        return Ok(None);
    };
    let (probe, values) = match column {
        Type => (
            "SELECT 1 FROM works",
            "SELECT id,sort_kind(kind) FROM works",
        ),
        Pdf => (
            "SELECT 1 FROM attachments",
            "SELECT work_id, max(CASE WHEN path IS NULL THEN 1
             WHEN role='main' THEN 4 WHEN role='supplement' THEN 3 ELSE 2 END)
             FROM attachments GROUP BY work_id",
        ),
        Tag => (
            "SELECT 1 FROM labels WHERE kind='tag'",
            // Keep work_labels outermost so GROUP BY streams the covering
            // (work_id, label_id) index instead of sorting every membership.
            "SELECT wl.work_id, group_concat(t.name,char(0) ORDER BY t.name)
             FROM work_labels wl CROSS JOIN labels t ON t.id=wl.label_id
             WHERE t.kind='tag' GROUP BY wl.work_id",
        ),
        Pmid => (
            "SELECT 1 FROM work_details WHERE pmid IS NOT NULL",
            "SELECT work_id,sort_number(pmid) FROM work_details WHERE pmid IS NOT NULL",
        ),
        // The primary key makes the minimum position unique per work. SQLite
        // takes the bare value in this aggregate from that exact row.
        Volume | Issue | Pages => (
            "SELECT 1 FROM work_metadata WHERE name=?1 AND author IS NULL",
            "SELECT work_id,sort_number(value) FROM (
                SELECT work_id,value,min(position) FROM work_metadata
                WHERE name=?1 AND author IS NULL GROUP BY work_id
             )",
        ),
        _ => return Ok(None),
    };
    if !cacheable(tx)? {
        return Ok(None);
    }
    if let Some(version) = refresh_version(tx, column.field())? {
        let args: &[&dyn rusqlite::ToSql] = if matches!(column, Volume | Issue | Pages) {
            &[&column.field()]
        } else {
            &[]
        };
        if !tx.prepare(probe)?.exists(args)? {
            return Ok(Some(("works", "w.id".into())));
        }
        tx.execute_batch(
            "DROP TABLE IF EXISTS temp.grid_sort_keys;
             CREATE TEMP TABLE grid_sort_keys (id INTEGER PRIMARY KEY,k);",
        )?;
        tx.execute(&format!("INSERT INTO temp.grid_sort_keys {values}"), args)?;
        // Reconcile the sparse keys against works, including missing values
        // exactly once. A stray external association cannot introduce a work.
        tx.execute_batch(
            "DELETE FROM temp.grid_sort_keys WHERE id NOT IN (SELECT id FROM works);
             INSERT INTO temp.grid_sort_keys SELECT id,NULL FROM works
                WHERE id NOT IN (SELECT id FROM temp.grid_sort_keys);
             CREATE INDEX temp.grid_sort_asc ON grid_sort_keys(k,id);
             CREATE INDEX temp.grid_sort_desc ON grid_sort_keys(k DESC,id);",
        )?;
        remember(tx, column.field(), version)?;
    }
    Ok(Some((
        "temp.grid_sort_keys",
        format!("{}, w.id", directed("w.k", direction)),
    )))
}

#[cfg(test)]
mod tests;
