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
    for (i, line) in text.lines().enumerate().skip(usize::from(qmd)) {
        if qmd && matches!(line.trim_end(), "---" | "...") {
            return Ok(i + 1);
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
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
            values(value, |s| accept(i + 1, s))?;
        }
    }
    if qmd {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(0)
}

// Support one scalar, one line of a block, or a flow-style list. A quoted
// filename may contain a comma or '#'. Never evaluate aliases or templates.
fn values(value: &str, mut accept: impl FnMut(&str) -> io::Result<()>) -> io::Result<()> {
    let mut quote = None;
    let mut escape = false;
    let list = value.starts_with('[');
    let mut start = usize::from(list);
    for (index, ch) in value.char_indices() {
        if escape {
            escape = false;
        } else if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else if q == '"' && ch == '\\' {
                escape = true;
            }
        } else if matches!(ch, '\'' | '"') {
            quote = Some(ch);
        } else if list && matches!(ch, ',' | ']') {
            scalar(&value[start..index], &mut accept)?;
            if ch == ']' {
                return Ok(());
            }
            start = index + 1;
        } else if ch == '#' && (index == 0 || value[..index].ends_with(char::is_whitespace)) {
            return scalar(&value[start..index], &mut accept);
        }
    }
    if quote.is_some() || list {
        return Err(ErrorKind::InvalidData.into());
    }
    scalar(value, &mut accept)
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
