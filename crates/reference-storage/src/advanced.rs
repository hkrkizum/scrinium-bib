//! Compile a small boolean grammar. Values travel together as one bound
//! JSON array so the same predicate works for totals, scopes and ordered IDs.
use crate::{Result, StorageError, index};
use rusqlite::{Transaction, params_from_iter};

const INVALID: StorageError = StorageError::InvalidField("query");

/// A single list of search conditions joined by a common operator.
/// Formatting quotes each literal. Validate the result with [inspect] before
/// submitting edited terms, as escaping can increase their encoded length.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlatQuery {
    /// True for OR, false for AND or a single condition.
    pub any: bool,
    /// Lowercase field names and unescaped values in input order. Bare words
    /// use the field "any". An empty value requests a missing field.
    pub terms: Vec<(String, String)>,
}

impl std::fmt::Display for FlatQuery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn quoted(f: &mut std::fmt::Formatter<'_>, text: &str) -> std::fmt::Result {
            write!(f, "\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
        }

        for (i, (field, value)) in self.terms.iter().enumerate() {
            if i > 0 {
                f.write_str(if self.any { " OR " } else { " AND " })?;
            }
            let field = index::trimmed(field);
            if field
                .contains(|c: char| c.is_whitespace() || matches!(c, '"' | '\\' | '(' | ')' | ':'))
            {
                quoted(f, &field)?;
            } else {
                f.write_str(&field)?;
            }
            f.write_str(":")?;
            quoted(f, value)?;
        }
        Ok(())
    }
}

/// Validate using the search compiler without accessing the database.
/// Mixed operators and parenthesized expressions return `Ok(None)` so
/// an editor can preserve their original text instead of losing grouping.
pub fn inspect(text: &str) -> Result<Option<FlatQuery>> {
    Ok(compile(text)?.flat)
}

#[derive(PartialEq)]
enum Token {
    And,
    Or,
    Open,
    Close,
    Term(String, String),
}

fn tokenize(text: &str) -> Result<Vec<Token>> {
    if text.len() > 4096 || text.contains('\0') {
        return Err(INVALID);
    }
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(first) = chars.next() {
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
                    Token::Term(name, word[i + 1..].to_owned())
                } else if !literal && word.eq_ignore_ascii_case("and") {
                    Token::And
                } else if !literal && word.eq_ignore_ascii_case("or") {
                    Token::Or
                } else {
                    Token::Term("any".to_owned(), word)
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
}

fn compile(text: &str) -> Result<Compiled> {
    let mut builder = Builder::default();
    let tokens = tokenize(text)?;
    let mut flat = Some(FlatQuery::default());
    let mut depth = 0;
    let mut expect_operand = true;
    let mut sql = "SELECT w.id FROM works w WHERE ?1 IS NOT NULL AND (".to_owned();
    for token in tokens {
        match token {
            Token::Open if expect_operand && depth < 10 => {
                flat = None;
                depth += 1;
                sql.push('(');
            }
            Token::Close if !expect_operand && depth > 0 => {
                depth -= 1;
                sql.push(')');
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
            Token::Term(name, value) if expect_operand => {
                sql.push('(');
                sql.push_str(&builder.condition(&name, &value)?);
                sql.push(')');
                if let Some(query) = &mut flat {
                    query.terms.push((name, value));
                }
                expect_operand = false;
            }
            _ => return Err(INVALID),
        }
    }
    if expect_operand || depth != 0 {
        return Err(INVALID);
    }
    sql.push(')');
    Ok(Compiled {
        sql,
        args: builder.args,
        flat,
    })
}

pub(super) fn candidates(tx: &Transaction<'_>, text: &str) -> Result<(String, String)> {
    let Compiled { sql, args, .. } = compile(text)?;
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
    args: Vec<String>,
}
impl Builder {
    fn bind(&mut self, value: String) -> String {
        let i = self.args.len();
        self.args.push(value);
        format!("(?1 ->> {i})")
    }
    fn condition(&mut self, name: &str, value: &str) -> Result<String> {
        let normalized = index::trimmed(value);
        let empty = normalized.is_empty();
        let arg = self.bind(match name {
            "doi" => index::doi(value),
            "issn" | "orcid" | "isbn" => index::number(value),
            "key" => value.to_owned(),
            "author" => index::author(value),
            _ => normalized.clone(),
        });
        let indexed = |column: &str, exact: bool| {
            let test = if empty {
                format!("coalesce({column},'')=''")
            } else if exact {
                format!("{column}={arg}")
            } else {
                format!("instr({column},{arg})>0")
            };
            format!("w.id IN (SELECT id FROM search_index WHERE {test})")
        };
        let has = |sql: String| format!("w.id {} IN ({sql})", if empty { "NOT" } else { "" });
        let predicate = match name {
            "pdf"=> match normalized.as_str(){
                "yes"=>"w.id IN (SELECT work_id FROM attachments WHERE path IS NOT NULL)".into(),
                "no"|""=>"w.id NOT IN (SELECT work_id FROM attachments WHERE path IS NOT NULL)".into(),
                "missing"=>"w.id IN (SELECT work_id FROM attachments WHERE path IS NULL)".into(),
                "main"|"supplement"|"other"=>format!("w.id IN (SELECT work_id FROM attachments WHERE role={arg} AND path IS NOT NULL)"),
                "managed"|"external"=>format!("w.id IN (SELECT work_id FROM attachments WHERE mode={arg} AND path IS NOT NULL)"),
                _=>return Err(INVALID),
            },
            "title"=>indexed("title",false),
            "author"=>indexed("authors",false),
            "journal"|"container"=>indexed("container",false),
            "abstract"=>indexed("summary",false),
            "doi"=>indexed("doi",true),
            "pmid"=>indexed("pmid",true),
            "key"=>format!("w.citation_key={arg}"),
            "kind"|"type"=>format!("w.kind={arg}"),
            "year" if empty=>"w.year IS NULL".into(),
            "year"=>{
                let (from,to)=normalized.split_once("..").unwrap_or((&normalized,&normalized));
                let from:i32=from.parse().map_err(|_|INVALID)?;
                let to:i32=to.parse().map_err(|_|INVALID)?;
                if from>to{return Err(INVALID)}
                format!("w.year BETWEEN {from} AND {to}")
            }
            "tag"|"collection"=>has(format!("SELECT wl.work_id FROM work_labels wl JOIN labels l ON wl.label_id=l.id WHERE l.kind='{name}' AND instr(search_text(l.name),{arg})>0")),
            "any" if !empty=>format!("w.id IN (SELECT id FROM search_index WHERE instr(title,{arg}) OR instr(authors,{arg}) OR instr(container,{arg}) OR instr(summary,{arg}) OR doi={arg} OR pmid={arg}
                 UNION ALL SELECT work_id FROM work_metadata WHERE instr(search_text(value),{arg}) OR instr(search_text(name),{arg})
                 UNION ALL SELECT wl.work_id FROM work_labels wl JOIN labels l ON wl.label_id=l.id WHERE instr(search_text(l.name),{arg}))
                 OR search_text(w.citation_key)={arg}"),
            "any"=>return Err(INVALID),
            _=>{
                let test = match name {
                    _ if empty => "value<>''".into(),
                    "orcid"|"isbn"|"issn" => format!("search_number(value)={arg} AND {arg}<>''"),
                    "pmcid"|"pii"|"nihmsid"|"arxiv"|"nlm-id" => format!("search_text(value)={arg}"),
                    _ => format!("instr(search_text(value),{arg})>0"),
                };
                let key=self.bind(name.to_owned());
                has(format!("SELECT work_id FROM work_metadata WHERE name={key} AND {test}"))
            }
        };
        Ok(predicate)
    }
}
