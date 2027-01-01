//! Advanced search syntax and editor round trips, independent of the query engine.
use crate::identifiers::trimmed;

/// An invalid or excessively complex search expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidQuery;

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
/// Formatting quotes each literal. Validate the result with [parse] before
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
            let field = trimmed(&term.field);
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

/// A token of a validated Boolean expression.
#[derive(PartialEq, Debug)]
pub enum Token {
    /// Conjunction.
    And,
    /// Disjunction.
    Or,
    /// Unary negation.
    Not,
    /// Begin a nested group.
    Open,
    /// End a nested group.
    Close,
    /// A literal or pattern in the original operand order.
    Term(Condition),
}

// Only the delimiter belongs to the query grammar. Leave all other
// escapes, whitespace and grouping for the regex parser.
fn pattern(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Result<String, InvalidQuery> {
    let mut value = String::new();
    while let Some(c) = chars.next() {
        match c {
            '/' => {
                if value.is_empty()
                    || chars
                        .peek()
                        .is_some_and(|c| !c.is_whitespace() && *c != ')')
                {
                    return Err(InvalidQuery);
                }
                return Ok(value);
            }
            '\\' => {
                let next = chars.next().ok_or(InvalidQuery)?;
                if next != '/' {
                    value.push('\\');
                }
                value.push(next);
            }
            _ => value.push(c),
        }
    }
    Err(InvalidQuery)
}

fn tokenize(text: &str) -> Result<Vec<Token>, InvalidQuery> {
    if text.len() > 4096 || text.contains('\0') {
        return Err(InvalidQuery);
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
                        '\\' if quoted => word.push(chars.next().ok_or(InvalidQuery)?),
                        ':' if !quoted && separator.is_none() => {
                            if chars.next_if_eq(&'/').is_some() {
                                let field = trimmed(&word);
                                if field.is_empty() {
                                    return Err(InvalidQuery);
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
                    current = chars.next().ok_or(InvalidQuery)?;
                }
                if word.is_empty() || (!literal && word.ends_with(':')) {
                    return Err(InvalidQuery);
                }
                // Prefer the delimiter outside a quoted field name. Older
                // queries may quote the whole term, including the delimiter.
                tokens.push(if let Some(i) = separator.or_else(|| word.find(':')) {
                    let name = trimmed(&word[..i]);
                    if name.is_empty() {
                        return Err(InvalidQuery);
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
        return Err(InvalidQuery);
    }
    Ok(tokens)
}

/// Ordered expression and the editable form for a single ungrouped operator.
#[derive(Debug)]
pub struct Expression {
    /// The validated expression, retaining all parentheses and negations.
    pub tokens: Vec<Token>,
    /// Mixed operators or grouping cannot be represented in the simple editor.
    pub flat: Option<FlatQuery>,
}

/// A single signed year or an inclusive ascending year range.
pub fn year_range(input: &str) -> Option<(i32, i32)> {
    let (from, to) = input.split_once("..").unwrap_or((input, input));
    let from = from.parse::<i32>().ok()?;
    let to = to.parse::<i32>().ok()?;
    (from <= to).then_some((from, to))
}

impl Condition {
    fn valid(&self) -> bool {
        if self.regex {
            return self.field != "pdf";
        }
        match self.field.as_str() {
            "any" => !trimmed(&self.value).is_empty(),
            "year" => {
                let value = trimmed(&self.value);
                value.is_empty() || year_range(&value).is_some()
            }
            "pdf" => matches!(
                trimmed(&self.value).as_str(),
                "yes"
                    | "no"
                    | ""
                    | "missing"
                    | "main"
                    | "supplement"
                    | "other"
                    | "managed"
                    | "external"
            ),
            _ => true,
        }
    }
}

/// Validate the grammar and enumerated fields. The search engine separately
/// compiles each regular expression under its resource limits.
pub fn parse(text: &str) -> Result<Expression, InvalidQuery> {
    let tokens = tokenize(text)?;
    let mut flat = Some(FlatQuery::default());
    let mut depth = 0;
    let mut expect_operand = true;
    let mut negated = false;
    for token in &tokens {
        match token {
            Token::Not if expect_operand => negated = !negated,
            Token::Open if expect_operand && depth < 10 => {
                flat = None;
                depth += 1;
                negated = false;
            }
            Token::Close if !expect_operand && depth > 0 => depth -= 1,
            Token::And | Token::Or if !expect_operand => {
                let any = *token == Token::Or;
                if let Some(query) = &mut flat {
                    if query.terms.len() > 1 && query.any != any {
                        flat = None;
                    } else {
                        query.any = any;
                    }
                }
                expect_operand = true;
            }
            Token::Term(term) if expect_operand && term.valid() => {
                if let Some(query) = &mut flat {
                    query.terms.push(Condition {
                        negated,
                        ..term.clone()
                    });
                }
                negated = false;
                expect_operand = false;
            }
            _ => return Err(InvalidQuery),
        }
    }
    if expect_operand || depth != 0 {
        return Err(InvalidQuery);
    }
    Ok(Expression { tokens, flat })
}
