//! Extract supported YAML fields with source locations, without expanding
//! aliases, executing tags or opening any declared paths.

use std::io::{self, ErrorKind};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Field {
    Bibliography,
    BibliographyStart,
    Nocite,
    Prose,
    Chapter,
    Settings,
    Uncertain,
}

pub(super) enum Purpose {
    Candidates,
    Check,
}

impl Purpose {
    fn field(&self, name: &str, value: &str, top: bool) -> Option<Field> {
        if matches!(self, Self::Candidates) {
            return (top && name == "bibliography").then_some(Field::Bibliography);
        }
        match name {
            "bibliography" if top => Some(Field::Bibliography),
            "nocite" if top => Some(Field::Nocite),
            "title" | "subtitle" | "author" | "abstract" | "description" | "keywords"
            | "thanks"
                if top =>
            {
                Some(Field::Prose)
            }
            "chapters" | "appendices" | "render" => Some(Field::Chapter),
            "metadata-files" | "metadata-file" => Some(Field::Settings),
            "bibliography" | "references" | "nocite" | "abstract" | "profile" | "<<" => {
                Some(Field::Uncertain)
            }
            "project" | "book" | "format" if value.starts_with('{') => Some(Field::Uncertain),
            // Pandoc may render citations in custom metadata. A field
            // outside the supported set cannot prove a work unused.
            _ if value.contains("[@") || value.contains("[-@") => Some(Field::Uncertain),
            _ => None,
        }
    }
}

pub(super) fn end(line: &str) -> bool {
    matches!(line.trim_end(), "---" | "...")
}

/// Return the line count to skip before scanning the document body.
pub(super) fn visit(
    text: &str,
    qmd: bool,
    purpose: Purpose,
    mut accept: impl FnMut(Field, usize, &str) -> io::Result<()>,
) -> io::Result<usize> {
    if qmd && text.lines().next().map(str::trim_end) != Some("---") {
        return Ok(0);
    }
    let mut active = None;
    let mut indent = 0;
    let mut block = false;
    let mut block_indent = None;
    let mut list = Flow::Closed;
    for (i, line) in text.lines().enumerate().skip(usize::from(qmd)) {
        if qmd && end(line) {
            if list != Flow::Closed {
                return Err(ErrorKind::InvalidData.into());
            }
            return Ok(i + 1);
        }
        let trimmed = line.trim();
        let depth = line.len() - line.trim_start_matches(' ').len();
        if block
            && (depth > indent || trimmed.is_empty())
            && let Some(field) = active
        {
            // Preserve Markdown indentation relative to the first nonempty
            // scalar line. In particular, code examples are not citations.
            if trimmed.is_empty() {
                if matches!(field, Field::Prose | Field::Nocite) {
                    accept(field, i + 1, "")?;
                }
            } else {
                let base = *block_indent.get_or_insert(depth);
                if depth < base {
                    return Err(ErrorKind::InvalidData.into());
                }
                accept(field, i + 1, &line[base..])?;
            }
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let value = if list != Flow::Closed {
            trimmed
        } else if active.is_some()
            && (depth > indent || (depth == indent && trimmed.starts_with("- ")))
        {
            trimmed.strip_prefix("- ").unwrap_or(trimmed).trim()
        } else {
            block = false;
            block_indent = None;
            indent = depth;
            active = None;
            let Some((name, content)) = trimmed.split_once(':') else {
                continue;
            };
            let name = name.trim().trim_matches(['\'', '"']);
            let value = content.trim();
            active = purpose.field(name, value, indent == 0);
            if active == Some(Field::Bibliography) && matches!(purpose, Purpose::Check) {
                accept(Field::BibliographyStart, i + 1, "")?;
            }
            if active == Some(Field::Uncertain) {
                accept(Field::Uncertain, i + 1, "")?;
                active = None;
                continue;
            }
            block = active.is_some()
                && matches!(
                    value.split_whitespace().next(),
                    Some("|" | "|-" | "|+" | ">" | ">-" | ">+")
                );
            value
        };
        if let Some(field) = active {
            list = values(value, list, |s| accept(field, i + 1, s))?;
        }
    }
    if qmd || list != Flow::Closed {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(0)
}

// Track separators across lines without joining values or losing line numbers.
#[derive(Clone, Copy, PartialEq)]
enum Flow {
    Closed,
    Value,
    Separator,
}

fn values(
    value: &str,
    flow: Flow,
    mut accept: impl FnMut(&str) -> io::Result<()>,
) -> io::Result<Flow> {
    let mut quote = None;
    let mut escape = false;
    let opening = flow == Flow::Closed && value.starts_with('[');
    let list = opening || flow != Flow::Closed;
    if flow == Flow::Separator && !value.starts_with([',', ']']) {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut start = usize::from(opening);
    let mut end = value.len();
    for (index, ch) in value.char_indices() {
        if escape {
            escape = false;
        } else if let Some(q) = quote {
            if ch == '\'' && q == '\'' && value[index + 1..].starts_with('\'') {
                escape = true;
            } else if ch == q {
                quote = None;
            } else if q == '"' && ch == '\\' {
                escape = true;
            }
        } else if matches!(ch, '\'' | '"') && value[start..index].trim().is_empty() {
            quote = Some(ch);
        } else if list && matches!(ch, ',' | ']') {
            if ch == ','
                && value[start..index].trim().is_empty()
                && !(index == 0 && flow == Flow::Separator)
            {
                return Err(ErrorKind::InvalidData.into());
            }
            scalar(&value[start..index], &mut accept)?;
            if ch == ']' {
                let tail = &value[index + 1..];
                if !tail.trim().is_empty()
                    && !(tail.starts_with(char::is_whitespace)
                        && tail.trim_start().starts_with('#'))
                {
                    return Err(ErrorKind::InvalidData.into());
                }
                return Ok(Flow::Closed);
            }
            start = index + 1;
        } else if ch == '#' && (index == 0 || value[..index].ends_with(char::is_whitespace)) {
            end = index;
            break;
        }
    }
    if quote.is_some() {
        return Err(ErrorKind::InvalidData.into());
    }
    let last = value[start..end].trim();
    scalar(last, &mut accept)?;
    Ok(if !list {
        Flow::Closed
    } else if last.is_empty() {
        Flow::Value
    } else {
        Flow::Separator
    })
}

fn scalar(value: &str, accept: &mut impl FnMut(&str) -> io::Result<()>) -> io::Result<()> {
    match value.trim() {
        "" | "|" | "|-" | "|+" | ">" | ">-" | ">+" => Ok(()),
        s if s.starts_with(['!', '*', '&']) => Err(ErrorKind::InvalidData.into()),
        s if s.starts_with('"') => {
            let decoded: String = serde_json::from_str(s).map_err(|_| ErrorKind::InvalidData)?;
            accept(&decoded)
        }
        s if s.starts_with('\'') => {
            let inner = s[1..].strip_suffix('\'').ok_or(ErrorKind::InvalidData)?;
            accept(&inner.replace("''", "'"))
        }
        s => accept(s),
    }
}
