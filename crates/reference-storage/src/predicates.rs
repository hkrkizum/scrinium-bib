//! Shared predicates for simple and advanced search on a single snapshot.
use crate::Result;
use rusqlite::Transaction;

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

#[cfg(test)]
mod tests {
    use super::probe_suffix;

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
}
