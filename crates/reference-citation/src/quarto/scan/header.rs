//! Read only the top-level field of interest. No YAML tags, includes or aliases.

use std::io::{self, ErrorKind};

/// Return the line count to skip before scanning the document body.
pub(super) fn visit(
    text: &str,
    qmd: bool,
    field: &str,
    mut accept: impl FnMut(usize, &str) -> io::Result<()>,
) -> io::Result<usize> {
    if qmd && text.lines().next().map(str::trim_end) != Some("---") {
        return Ok(0);
    }
    let mut active = false;
    let mut list = Flow::Closed;
    for (i, line) in text.lines().enumerate().skip(usize::from(qmd)) {
        if qmd && matches!(line.trim_end(), "---" | "...") {
            if list != Flow::Closed {
                return Err(ErrorKind::InvalidData.into());
            }
            return Ok(i + 1);
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if list != Flow::Closed {
            list = values(trimmed, list, |s| accept(i + 1, s))?;
            continue;
        }
        let value = if !line.starts_with(char::is_whitespace) && !line.starts_with("- ") {
            let Some((name, content)) = line.split_once(':') else {
                active = false;
                continue;
            };
            active = name.trim().trim_matches(['\'', '"']) == field;
            content.trim()
        } else {
            trimmed.strip_prefix("- ").unwrap_or(trimmed).trim()
        };
        if active {
            list = values(value, list, |s| accept(i + 1, s))?;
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
