//! Only closed enum variants select SQL expressions. Each expression yields
//! one scalar per work without multiplying authors, labels or attachments.
use crate::{Result, index};
use reference_application::{SearchSort, SortColumn, SortDirection};
use reference_domain::ReferenceKind;
use rusqlite::{Connection, Transaction, functions::FunctionFlags};

// Numeric groups compare by significant digit count, then by digits. No integer
// conversion, even for a long article number or a compound page range.
fn natural(text: &str) -> Option<String> {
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
         CREATE INDEX IF NOT EXISTS search_sort_lead ON search_index({LEAD},id);
         CREATE INDEX IF NOT EXISTS search_sort_publication ON search_index({PUBLICATION},id);"
    ))?;
    Ok(())
}

fn indexed(sort: SearchSort) -> Option<&'static str> {
    match sort {
        SearchSort::Column(SortColumn::Lead, _) => Some(LEAD),
        SearchSort::Column(SortColumn::Publication, _) => Some(PUBLICATION),
        SearchSort::Column(SortColumn::Title, _) => Some(TITLE),
        _ => None,
    }
}

pub(super) fn source(tx: &Transaction<'_>, sort: SearchSort) -> Result<&'static str> {
    if indexed(sort).is_some() {
        index::sync(tx)?;
        Ok("search_index")
    } else {
        Ok("works")
    }
}

pub(super) fn order(sort: SearchSort, outer: bool) -> String {
    use reference_application::SortColumn::*;
    let (column, direction) = match sort {
        SearchSort::Registration => return "w.id".into(),
        SearchSort::Title => return "w.title, w.id".into(),
        SearchSort::YearDescending => return "w.year DESC NULLS LAST, w.id".into(),
        SearchSort::Column(column, direction) => (column, direction),
    };
    let key = match column {
        Lead | Publication | Title => {
            let key = indexed(sort).unwrap_or(TITLE);
            if outer {
                format!("(SELECT {key} FROM search_index WHERE id=w.id)")
            } else {
                key.to_owned()
            }
        }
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
        Doi => "nullif(trim(w.doi,char(9,10,11,12,13,32)),'')".into(),
        Pmid => "(SELECT sort_number(pmid) FROM work_details WHERE work_id=w.id)".into(),
    };
    let direction = match direction {
        SortDirection::Ascending => "ASC",
        SortDirection::Descending => "DESC",
    };
    format!("{key} {direction} NULLS LAST, w.id")
}
