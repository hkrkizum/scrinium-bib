//! SQLite functions, expressions and covering indexes used by column sorts.
use crate::Result;
use reference_application::identifiers::trimmed;
use reference_domain::ReferenceKind;
use rusqlite::{Connection, Transaction, functions::FunctionFlags};

// Numeric groups compare by significant digit count, then by digits. No integer
// conversion, even for a long article number or a compound page range.
fn natural(text: &str) -> Option<String> {
    if !text.is_empty() && text.bytes().all(|c| c.is_ascii_digit()) {
        let digits = text.trim_start_matches('0');
        return Some(format!("0{:020}{digits}", digits.len()));
    }
    let value = trimmed(text);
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

pub(super) const DOI: &str = "nullif(trim(doi,char(9,10,11,12,13,32)),'')";
pub(super) const TITLE: &str = "nullif(trim(title,char(9,10,11,12,13,32)),'')";
pub(super) const LEAD: &str = "nullif(substr(authors,1,instr(authors||char(10),char(10))-1),'')";
pub(super) const PUBLICATION: &str = "nullif(trim(container,char(9,10,11,12,13,32)),'')";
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
