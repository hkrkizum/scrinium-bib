//! Compile a small boolean grammar. Literals travel together as one bound
//! JSON array. Regex predicates reference precompiled patterns by slot.
mod patterns;

use self::patterns::{INVALID, Patterns};
use crate::{Result, index};
use rusqlite::{Transaction, params_from_iter};

pub use reference_application::advanced::{Condition, FlatQuery};
use reference_application::advanced::{Expression, Token, parse, year_range};

/// Validate using the search compiler without accessing the database.
/// Mixed operators and parenthesized expressions return `Ok(None)` so
/// an editor can preserve their original text instead of losing grouping.
pub fn inspect(text: &str) -> Result<Option<FlatQuery>> {
    Ok(compile(text, None)?.flat)
}

struct Compiled {
    sql: String,
    args: Vec<String>,
    flat: Option<FlatQuery>,
    patterns: Patterns,
}

// Under a mandatory indexed constraint, keep grouped alternatives as filters.
// Otherwise SQLite may walk every posting of every OR branch and look up
// each work separately, even when one covering index supplies the whole range.
// Return only the closing tokens of positive top-level disjunctions.
fn scoped_groups(tokens: &[Token]) -> Vec<usize> {
    let mut depth = 0usize;
    let mut scoped = false;
    let mut alternatives = false;
    let mut groups = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        match token {
            Token::Not | Token::Or if depth == 0 => return Vec::new(),
            Token::Term(term) if depth == 0 && !term.regex => {
                scoped |= matches!(term.field.as_str(), "year" | "key");
            }
            Token::Open => depth += 1,
            Token::Or if depth == 1 => alternatives = true,
            Token::Close => {
                depth = depth.saturating_sub(1);
                if depth == 0 && alternatives {
                    groups.push(i);
                    alternatives = false;
                }
            }
            _ => {}
        }
    }
    if scoped { groups } else { Vec::new() }
}

// Jump to the next distinct spelling using the metadata_name B-tree. A
// SELECT DISTINCT scan would touch every row (e.g. every author affiliation).
// Normalize just this dictionary, once per query snapshot, then seek the
// original names in the same index. No SQLite schema functions or rewrite
// of existing NBIB metadata are needed, even after out-of-app edits.
const FIELD_NAMES: &str = "
    WITH RECURSIVE spellings(raw) AS (
        SELECT min(name) FROM work_metadata
        UNION ALL
        SELECT (SELECT min(name) FROM work_metadata WHERE name > raw)
          FROM spellings WHERE raw IS NOT NULL
    ), fields AS MATERIALIZED (
        SELECT raw, search_field(raw) AS normalized FROM spellings WHERE raw IS NOT NULL
    )
";

fn compile(text: &str, tx: Option<&Transaction<'_>>) -> Result<Compiled> {
    let mut builder = Builder::default();
    let Expression { tokens, flat } = parse(text).map_err(|_| INVALID)?;
    let filters = scoped_groups(&tokens);
    let mut negated = false;
    let mut sql = "SELECT w.id FROM works w WHERE ?1 IS NOT NULL AND (".to_owned();
    for (i, token) in tokens.into_iter().enumerate() {
        match token {
            // SQLite gives NOT higher precedence than AND, and AND higher
            // precedence than OR. Each leaf and group gets its own parentheses.
            Token::Not => negated = !negated,
            Token::Open => {
                sql.push_str(if negated { "NOT (" } else { "(" });
                negated = false;
            }
            Token::Close => {
                sql.push(')');
                if filters.contains(&i) {
                    sql.push_str(" IS TRUE");
                }
            }
            Token::And => sql.push_str(" AND "),
            Token::Or => sql.push_str(" OR "),
            Token::Term(term) => {
                sql.push_str(if negated { "NOT (" } else { "(" });
                let condition = if term.regex {
                    builder.regex_condition(&term.field, &term.value)?
                } else {
                    builder.condition(&term.field, &term.value, tx)?
                };
                sql.push_str(&condition);
                sql.push(')');
                negated = false;
            }
        }
    }
    sql.push(')');
    if builder.metadata {
        sql.insert_str(0, FIELD_NAMES);
    }
    Ok(Compiled {
        sql,
        args: builder.args,
        patterns: builder.patterns,
        flat,
    })
}

pub(super) fn candidates(tx: &Transaction<'_>, text: &str) -> Result<(String, String)> {
    let Compiled {
        sql,
        args,
        patterns,
        ..
    } = compile(text, Some(tx))?;
    patterns.register(tx)?;
    let slots = std::iter::repeat_n("?", args.len())
        .collect::<Vec<_>>()
        .join(",");
    let values = tx.query_row(
        &format!("SELECT json_array({slots})"),
        params_from_iter(args),
        |row| row.get(0),
    )?;
    Ok((sql, values))
}

#[derive(Default)]
struct Builder {
    metadata: bool,
    args: Vec<String>,
    patterns: Patterns,
}
impl Builder {
    fn regex_condition(&mut self, field: &str, value: &str) -> Result<String> {
        let slot = self.patterns.slot(value)?;
        let test = |column: &str| format!("query_regex({slot},{column})");
        let author = test("coalesce(organization, trim(family || ' ' || given_name))");
        let keys = || {
            format!(
                "{} OR {} OR w.id IN (SELECT work_id FROM citation_ids WHERE {})",
                test("w.citation_key"),
                test("w.citation_label"),
                test("search_citation_id(token)")
            )
        };
        let labels = format!(
            "SELECT wl.work_id FROM work_labels wl JOIN labels l ON wl.label_id=l.id WHERE {}",
            test("l.name")
        );
        // Test each author, label and metadata value separately so anchors
        // apply to a single value and a match cannot cross record boundaries.
        Ok(match field {
            "title" => test("w.title"),
            "author" => format!("w.id IN (SELECT work_id FROM authors WHERE {author})"),
            "journal" | "container" => test("w.container_title"),
            "doi" => test("w.doi"),
            "kind" | "type" => test("w.kind"),
            "key" => keys(),
            "year" => test("CAST(w.year AS TEXT)"),
            "abstract" | "pmid" => {
                let column = if field == "abstract" {
                    "abstract_text"
                } else {
                    "pmid"
                };
                format!(
                    "w.id IN (SELECT work_id FROM work_details WHERE {})",
                    test(column)
                )
            }
            "tag" | "collection" => format!("w.id IN ({labels} AND l.kind='{field}')"),
            "any" => format!(
                "{} OR {} OR {} OR {} OR w.id IN (
                   SELECT work_id FROM authors WHERE {author}
                   UNION ALL SELECT work_id FROM work_details WHERE {} OR {}
                   UNION ALL SELECT work_id FROM work_metadata WHERE {} OR {}
                   UNION ALL {labels})",
                test("w.title"),
                keys(),
                test("w.container_title"),
                test("w.doi"),
                test("abstract_text"),
                test("pmid"),
                test("name"),
                test("value")
            ),
            _ => format!("w.id IN ({})", self.metadata_rows(field, &test("value"))),
        })
    }

    fn bind(&mut self, value: String) -> String {
        let i = self.args.len();
        self.args.push(value);
        format!("(?1 ->> {i})")
    }
    fn metadata_rows(&mut self, name: &str, test: &str) -> String {
        self.metadata = true;
        let key = self.bind(name.to_owned());
        format!(
            "SELECT work_id FROM work_metadata
                 WHERE name IN (SELECT raw FROM fields WHERE normalized={key}) AND {test}"
        )
    }

    fn condition(
        &mut self,
        name: &str,
        value: &str,
        tx: Option<&Transaction<'_>>,
    ) -> Result<String> {
        let normalized = index::trimmed(value);
        let empty = normalized.is_empty();
        let column = match name {
            "title" => Some("title"),
            "author" => Some("authors"),
            "journal" | "container" => Some("container"),
            "abstract" => Some("summary"),
            _ => None,
        };
        if let Some(column) = column {
            let term = if name == "author" {
                index::author(value)
            } else {
                normalized
            };
            // Keep each leaf local to its AND/OR/NOT group. Empty predicates
            // include NULL fields and cannot be reduced to a phrase search.
            if empty {
                return Ok(format!(
                    "w.id IN (SELECT id FROM search_index WHERE search_blank({column}))"
                ));
            }
            if let Some(tx) = tx
                && let Some(ids) = crate::predicates::phrase_ids(tx, column, &term)?
            {
                let arg = self.bind(ids);
                return Ok(format!("w.id IN (SELECT value FROM json_each({arg}))"));
            }
            let arg = self.bind(term);
            return Ok(format!(
                "w.id IN (SELECT id FROM search_index WHERE instr({column},{arg})>0)"
            ));
        }
        let arg = self.bind(match name {
            "doi" => index::doi(value),
            "pmid" => index::pmid(value),
            "issn" | "orcid" | "isbn" => index::number(value),
            "key" => value.to_owned(),
            _ => normalized.clone(),
        });
        let exact = |column: &str| {
            let test = if empty {
                format!("search_blank({column})")
            } else {
                format!("{column}={arg}")
            };
            format!("w.id IN (SELECT id FROM search_index WHERE {test})")
        };
        let has = |sql: String| format!("w.id {} IN ({sql})", if empty { "NOT" } else { "" });
        let predicate = match name {
            "pdf"=> match normalized.as_str(){
                "yes"=>crate::predicates::HAS_PDF.into(),
                "no"|""=>format!("NOT {}",crate::predicates::HAS_PDF),
                "missing"=>"w.id IN (SELECT work_id FROM attachments WHERE path IS NULL)".into(),
                "main"|"supplement"|"other"=>format!("w.id IN (SELECT work_id FROM attachments WHERE role={arg} AND path IS NOT NULL)"),
                "managed"|"external"=>format!("w.id IN (SELECT work_id FROM attachments WHERE mode={arg} AND path IS NOT NULL)"),
                _=>return Err(INVALID),
            },
            "doi"=>exact("doi"),
            "pmid"=>exact("pmid"),
            "key"=>index::key_predicate(value, &arg, false),
            "kind"|"type"=>format!("w.kind={arg}"),
            "year" if empty=>"w.year IS NULL".into(),
            "year"=>{
                let (from,to)=year_range(&normalized).ok_or(INVALID)?;
                format!("w.year IS NOT NULL AND w.year BETWEEN {from} AND {to}")
            }
            "tag"|"collection"=>has(format!("SELECT wl.work_id FROM work_labels wl JOIN labels l ON wl.label_id=l.id WHERE l.kind='{name}' AND instr(search_text(l.name),{arg})>0")),
            "any" if !empty=>format!("w.id IN (SELECT id FROM search_index WHERE instr(title,{arg}) OR instr(authors,{arg}) OR instr(container,{arg}) OR instr(summary,{arg}) OR doi={arg} OR pmid={arg}
                 UNION ALL SELECT work_id FROM work_metadata WHERE instr(search_text(value),{arg}) OR instr(search_text(name),{arg})
                 UNION ALL SELECT wl.work_id FROM work_labels wl JOIN labels l ON wl.label_id=l.id WHERE instr(search_text(l.name),{arg}))
                 OR {}", index::key_predicate(&normalized, &arg, true)),
            "any"=>return Err(INVALID),
            _=>{
                let test = match name {
                    _ if empty => "NOT search_blank(value)".into(),
                    "orcid"|"isbn"|"issn" => format!("search_number(value)={arg} AND {arg}<>''"),
                    "pmcid"|"pii"|"nihmsid"|"arxiv"|"nlm-id" => format!("search_text(value)={arg}"),
                    _ => format!("instr(search_text(value),{arg})>0"),
                };
                has(self.metadata_rows(name, &test))
            }
        };
        Ok(predicate)
    }
}

#[cfg(test)]
mod tests {
    use super::candidates;
    use crate::{Result, SqliteStore};

    #[test]
    fn named_search_seeks_distinct_labels_and_uses_the_existing_index() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = SqliteStore::open(dir.path().join("library"))?;
        let tx = store.db.transaction()?;
        for query in ["sTaT:medline", "STAT:/MED/", r#"NOT STAT:"""#] {
            let (sql, params) = candidates(&tx, query)?;
            let plan = tx
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
                .query_map([params], |row| row.get::<_, String>(3))?
                .collect::<rusqlite::Result<Vec<_>>>()?
                .join("\n");
            assert!(plan.contains("metadata_name (name>?)"), "{plan}");
            assert!(plan.contains("metadata_name (name=?)"), "{plan}");
            assert!(!plan.contains("SCAN work_metadata"), "{plan}");
        }
        Ok(())
    }
}
