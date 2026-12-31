//! Compile a small boolean grammar. Literals travel together as one bound
//! JSON array. Regex predicates reference precompiled patterns by slot.
mod patterns;

use self::patterns::{INVALID, Patterns};
use crate::{Result, index};
use rusqlite::{Transaction, params_from_iter};

/// One editable leaf of an advanced search expression.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Condition {
    /// Lowercase field name, or "any" for a bare word.
    pub field: String,
    /// Unquoted literal or raw pattern without slash delimiters.
    /// An empty literal requests a missing value.
    pub value: String,
    /// Match original text using Rust regex syntax.
    pub regex: bool,
    /// Apply unary NOT before combining this leaf with another condition.
    pub negated: bool,
}

/// A single list of search conditions joined by a common operator.
/// Formatting quotes each literal. Validate the result with [inspect] before
/// submitting edited terms, as escaping can increase their encoded length.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlatQuery {
    /// True for OR, false for AND or a single condition.
    pub any: bool,
    /// Conditions in input order.
    pub terms: Vec<Condition>,
}

impl std::fmt::Display for FlatQuery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn quoted(f: &mut std::fmt::Formatter<'_>, text: &str) -> std::fmt::Result {
            write!(f, "\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
        }

        for (i, term) in self.terms.iter().enumerate() {
            if i > 0 {
                f.write_str(if self.any { " OR " } else { " AND " })?;
            }
            if term.negated {
                f.write_str("NOT ")?;
            }
            let field = index::trimmed(&term.field);
            if field
                .contains(|c: char| c.is_whitespace() || matches!(c, '"' | '\\' | '(' | ')' | ':'))
            {
                quoted(f, &field)?;
            } else {
                f.write_str(&field)?;
            }
            if term.regex {
                let mut encoded = String::new();
                let mut escaped = false;
                for c in term.value.chars() {
                    if c == '/' && !escaped {
                        encoded.push('\\');
                    }
                    encoded.push(c);
                    escaped = !escaped && c == '\\';
                }
                if escaped {
                    // An unmatched escape would absorb the closing delimiter
                    // and reinterpret the next row. Emit an invalid empty regex.
                    encoded.clear();
                }
                write!(f, ":/{encoded}/")?;
            } else {
                f.write_str(":")?;
                quoted(f, &term.value)?;
            }
        }
        Ok(())
    }
}

/// Validate using the search compiler without accessing the database.
/// Mixed operators and parenthesized expressions return `Ok(None)` so
/// an editor can preserve their original text instead of losing grouping.
pub fn inspect(text: &str) -> Result<Option<FlatQuery>> {
    Ok(compile(text, None)?.flat)
}

#[derive(PartialEq)]
enum Token {
    And,
    Or,
    Not,
    Open,
    Close,
    Term(Condition),
}

// Only the delimiter belongs to the query grammar. Leave all other
// escapes, whitespace and grouping for the regex parser.
fn pattern(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Result<String> {
    let mut value = String::new();
    while let Some(c) = chars.next() {
        match c {
            '/' => {
                if value.is_empty()
                    || chars
                        .peek()
                        .is_some_and(|c| !c.is_whitespace() && *c != ')')
                {
                    return Err(INVALID);
                }
                return Ok(value);
            }
            '\\' => {
                let next = chars.next().ok_or(INVALID)?;
                if next != '/' {
                    value.push('\\');
                }
                value.push(next);
            }
            _ => value.push(c),
        }
    }
    Err(INVALID)
}

fn tokenize(text: &str) -> Result<Vec<Token>> {
    if text.len() > 4096 || text.contains('\0') {
        return Err(INVALID);
    }
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    'tokens: while let Some(first) = chars.next() {
        match first {
            '(' => tokens.push(Token::Open),
            ')' => tokens.push(Token::Close),
            c if c.is_whitespace() => continue,
            _ => {
                let mut word = String::new();
                let mut separator = None;
                let (mut quoted, mut literal) = (false, false);
                let mut current = first;
                loop {
                    match current {
                        '"' => {
                            quoted = !quoted;
                            literal = true;
                        }
                        '\\' if quoted => word.push(chars.next().ok_or(INVALID)?),
                        ':' if !quoted && separator.is_none() => {
                            if chars.next_if_eq(&'/').is_some() {
                                let field = index::trimmed(&word);
                                if field.is_empty() {
                                    return Err(INVALID);
                                }
                                tokens.push(Token::Term(Condition {
                                    field,
                                    value: pattern(&mut chars)?,
                                    regex: true,
                                    negated: false,
                                }));
                                continue 'tokens;
                            }
                            separator = Some(word.len());
                            word.push(':');
                            literal = false;
                        }
                        c => word.push(c),
                    }
                    if !quoted
                        && chars
                            .peek()
                            .is_none_or(|c| c.is_whitespace() || matches!(c, '(' | ')'))
                    {
                        break;
                    }
                    current = chars.next().ok_or(INVALID)?;
                }
                if word.is_empty() || (!literal && word.ends_with(':')) {
                    return Err(INVALID);
                }
                // Prefer the delimiter outside a quoted field name. Older
                // queries may quote the whole term, including the delimiter.
                tokens.push(if let Some(i) = separator.or_else(|| word.find(':')) {
                    let name = index::trimmed(&word[..i]);
                    if name.is_empty() {
                        return Err(INVALID);
                    }
                    Token::Term(Condition {
                        field: name,
                        value: word[i + 1..].to_owned(),
                        ..Default::default()
                    })
                } else if !literal && word.eq_ignore_ascii_case("and") {
                    Token::And
                } else if !literal && word.eq_ignore_ascii_case("or") {
                    Token::Or
                } else if !literal && word.eq_ignore_ascii_case("not") {
                    Token::Not
                } else {
                    Token::Term(Condition {
                        field: "any".into(),
                        value: word,
                        ..Default::default()
                    })
                });
            }
        }
    }
    if tokens.is_empty() || tokens.len() > 80 {
        return Err(INVALID);
    }
    Ok(tokens)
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
    let tokens = tokenize(text)?;
    let filters = scoped_groups(&tokens);
    let mut flat = Some(FlatQuery::default());
    let mut depth = 0;
    let mut expect_operand = true;
    let mut negated = false;
    let mut sql = "SELECT w.id FROM works w WHERE ?1 IS NOT NULL AND (".to_owned();
    for (i, token) in tokens.into_iter().enumerate() {
        match token {
            // SQLite gives NOT higher precedence than AND, and AND higher
            // precedence than OR. Each leaf and group gets its own parentheses.
            Token::Not if expect_operand => negated = !negated,
            Token::Open if expect_operand && depth < 10 => {
                flat = None;
                depth += 1;
                sql.push_str(if negated { "NOT (" } else { "(" });
                negated = false;
            }
            Token::Close if !expect_operand && depth > 0 => {
                depth -= 1;
                sql.push(')');
                if filters.contains(&i) {
                    sql.push_str(" IS TRUE");
                }
            }
            Token::And | Token::Or if !expect_operand => {
                let any = token == Token::Or;
                sql.push_str(if any { " OR " } else { " AND " });
                if let Some(query) = &mut flat {
                    if query.terms.len() > 1 && query.any != any {
                        flat = None;
                    } else {
                        query.any = any;
                    }
                }
                expect_operand = true;
            }
            Token::Term(mut term) if expect_operand => {
                term.negated = negated;
                sql.push_str(if negated { "NOT (" } else { "(" });
                let condition = if term.regex {
                    builder.regex_condition(&term.field, &term.value)?
                } else {
                    builder.condition(&term.field, &term.value, tx)?
                };
                sql.push_str(&condition);
                sql.push(')');
                if let Some(query) = &mut flat {
                    query.terms.push(term);
                }
                negated = false;
                expect_operand = false;
            }
            _ => return Err(INVALID),
        }
    }
    if expect_operand || depth != 0 {
        return Err(INVALID);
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
        if field == "pdf" {
            // Attachment status is an enumerated filter, not a text field.
            return Err(INVALID);
        }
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
                let (from,to)=normalized.split_once("..").unwrap_or((&normalized,&normalized));
                let from:i32=from.parse().map_err(|_|INVALID)?;
                let to:i32=to.parse().map_err(|_|INVALID)?;
                if from>to{return Err(INVALID)}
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
