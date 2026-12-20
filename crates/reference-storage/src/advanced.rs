//! Compile a small boolean grammar. Values travel together as one bound
//! JSON array so the same predicate works for totals, scopes and ordered IDs.
use crate::{Result, StorageError, index};
use rusqlite::{Transaction, params_from_iter};

const INVALID: StorageError = StorageError::InvalidField("query");

#[derive(PartialEq)]
enum Token {
    And,
    Or,
    Open,
    Close,
    Term(String),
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
                let (mut quoted, mut literal) = (false, false);
                let mut current = first;
                loop {
                    match current {
                        '"' => {
                            quoted = !quoted;
                            literal = true;
                        }
                        '\\' if quoted => word.push(chars.next().ok_or(INVALID)?),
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
                tokens.push(if !literal && word.eq_ignore_ascii_case("and") {
                    Token::And
                } else if !literal && word.eq_ignore_ascii_case("or") {
                    Token::Or
                } else {
                    Token::Term(word)
                });
            }
        }
    }
    if tokens.is_empty() || tokens.len() > 80 {
        return Err(INVALID);
    }
    Ok(tokens)
}

pub(super) fn candidates(tx: &Transaction<'_>, text: &str) -> Result<(String, String)> {
    let mut builder = Builder::default();
    let tokens = tokenize(text)?;
    let mut depth = 0;
    let mut expect_operand = true;
    let mut sql = "SELECT w.id FROM works w WHERE ?1 IS NOT NULL AND (".to_owned();
    for token in tokens {
        match token {
            Token::Open if expect_operand && depth < 10 => {
                depth += 1;
                sql.push('(');
            }
            Token::Close if !expect_operand && depth > 0 => {
                depth -= 1;
                sql.push(')');
            }
            Token::And | Token::Or if !expect_operand => {
                sql.push_str(if token == Token::And { " AND " } else { " OR " });
                expect_operand = true;
            }
            Token::Term(t) if expect_operand => {
                sql.push('(');
                sql.push_str(&builder.condition(&t)?);
                sql.push(')');
                expect_operand = false;
            }
            _ => return Err(INVALID),
        }
    }
    if expect_operand || depth != 0 {
        return Err(INVALID);
    }
    sql.push(')');
    let slots = std::iter::repeat_n("?", builder.args.len())
        .collect::<Vec<_>>()
        .join(",");
    let values = tx.query_row(
        &format!("SELECT json_array({slots})"),
        params_from_iter(builder.args),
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
    fn condition(&mut self, word: &str) -> Result<String> {
        let (name, value) = word.split_once(':').unwrap_or(("any", word));
        if name.is_empty() {
            return Err(INVALID);
        }
        let name = index::trimmed(name);
        let normalized = index::trimmed(value);
        let empty = normalized.is_empty();
        let arg = self.bind(match name.as_str() {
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
        let predicate = match name.as_str() {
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
                let test = match name.as_str() {
                    _ if empty => "value<>''".into(),
                    "orcid"|"isbn"|"issn" => format!("search_number(value)={arg} AND {arg}<>''"),
                    "pmcid"|"pii"|"nihmsid"|"arxiv"|"nlm-id" => format!("search_text(value)={arg}"),
                    _ => format!("instr(search_text(value),{arg})>0"),
                };
                let key=self.bind(name);
                has(format!("SELECT work_id FROM work_metadata WHERE name={key} AND {test}"))
            }
        };
        Ok(predicate)
    }
}
