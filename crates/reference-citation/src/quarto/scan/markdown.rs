//! A source-position preserving subset of Pandoc's Markdown citation syntax.

mod blocks;

use super::super::valid_key;
use std::io::{self, ErrorKind};

#[derive(Default)]
pub(super) struct Document {
    blocks: blocks::Blocks,
    ticks: usize,
    comment: bool,
    include: bool,
    display_math: bool,
    bracket: Option<Group>,
}

#[derive(Default)]
struct Group {
    seen: bool,
    continues: bool,
}

impl Document {
    pub(super) fn finish(&self) -> io::Result<()> {
        if self.blocks.unfinished()
            || self.comment
            || self.ticks > 0
            || self.include
            || self.display_math
        {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(())
    }

    pub(super) fn scan(
        &mut self,
        line: &str,
        mut emit: impl FnMut(&str, bool, Option<String>) -> io::Result<()>,
    ) -> io::Result<()> {
        if line.trim().is_empty() {
            self.bracket = None;
        }
        let line = if self.comment || self.ticks > 0 || self.display_math {
            line
        } else if let Some(prose) = self.blocks.prose(line)? {
            prose
        } else {
            return Ok(());
        };
        let mut text = line;
        let mut locator = false;
        while let Some(ch) = text.chars().next() {
            let following = locator;
            if !ch.is_whitespace() {
                locator = false;
            }
            if self.display_math {
                if let Some(rest) = text.strip_prefix("$$") {
                    self.display_math = false;
                    text = rest;
                } else {
                    text = &text[ch.len_utf8()..];
                }
            } else if self.comment {
                let Some((_, rest)) = text.split_once("-->") else {
                    break;
                };
                self.comment = false;
                text = rest;
            } else if ch == '`' {
                let ticks = run(text, ch);
                if self.ticks == 0 {
                    self.ticks = ticks;
                } else if self.ticks == ticks {
                    self.ticks = 0;
                }
                text = &text[ticks..];
            } else if self.ticks > 0 {
                text = &text[ch.len_utf8()..];
            } else if text.starts_with("<!--") {
                self.comment = true;
                text = &text[4..];
            } else if text.starts_with("{{<") && text[3..].trim_start().starts_with("include") {
                // Keep collecting evidence around the unexpanded material.
                self.include = true;
                text = text.split_once(">}}").map_or("", |(_, rest)| rest);
            } else if ch == '\\' {
                let mut iter = text[1..].chars();
                iter.next();
                text = iter.as_str();
            } else if let Some(rest) = text.strip_prefix("$$") {
                self.display_math = true;
                text = rest;
            } else if ch == '$'
                && let Some(rest) = inline_math(&text[1..])
            {
                text = rest;
            } else if ch == '<'
                && let Some(rest) = autolink(&text[1..])
            {
                text = rest;
            } else if ch == '[' {
                self.bracket = Some(Group {
                    seen: following,
                    continues: following,
                });
                text = &text[1..];
            } else if ch == ']' {
                self.bracket = None;
                text = if let Some(destination) = text.strip_prefix("](") {
                    after_link(destination)?
                } else {
                    &text[1..]
                };
            } else if ch == ';'
                && let Some(group) = &mut self.bracket
            {
                group.continues = group.seen;
                text = &text[1..];
            } else if ch == '@' && boundary(&line[..line.len() - text.len()]) {
                let (key, rest) = citation(&text[1..])?;
                if let Some(key) = key {
                    let fresh = if key == "*" {
                        false
                    } else if let Some(group) = &mut self.bracket {
                        group.seen = true;
                        !std::mem::take(&mut group.continues)
                    } else {
                        locator = true;
                        true
                    };
                    emit(key, fresh, numeric_locator(rest, self.bracket.is_some()))?;
                }
                text = rest;
            } else {
                text = &text[ch.len_utf8()..];
            }
        }
        Ok(())
    }
}

// Only consume an unambiguous closing delimiter. A price such as "$5"
// followed by a citation must not hide the remainder of the paragraph.
fn inline_math(after: &str) -> Option<&str> {
    if after.starts_with(char::is_whitespace) {
        return None;
    }
    let mut chars = after.chars();
    let mut previous = None;
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            chars.next();
        } else if ch == '$' {
            return (!previous.is_some_and(char::is_whitespace)
                && !chars.as_str().starts_with(|c: char| c.is_ascii_digit()))
            .then_some(chars.as_str());
        }
        previous = Some(ch);
    }
    None
}

fn autolink(after: &str) -> Option<&str> {
    let (scheme, _) = after.split_at_checked(4)?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("mail") {
        return None;
    }
    let (link, rest) = after.split_once('>')?;
    let (protocol, _) = link.split_once(':')?;
    (!link.contains(char::is_whitespace)
        && ["http", "https", "mailto"]
            .iter()
            .any(|s| protocol.eq_ignore_ascii_case(s)))
    .then_some(rest)
}

fn after_link(destination: &str) -> io::Result<&str> {
    let mut chars = destination.chars();
    let mut depth = 1usize;
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                chars.next();
            }
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(chars.as_str());
                }
            }
            _ => {}
        }
    }
    Err(ErrorKind::InvalidData.into())
}

fn run(text: &str, marker: char) -> usize {
    text.chars().take_while(|&ch| ch == marker).count()
}

// A hyphen in -@key suppresses the author, not the citation. An email
// local-part or path before the marker is not a citation boundary.
fn boundary(prefix: &str) -> bool {
    let before = prefix.strip_suffix('-').unwrap_or(prefix);
    !before.ends_with(|ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '/' | '+' | '@'))
}

fn citation(text: &str) -> io::Result<(Option<&str>, &str)> {
    if let Some(inner) = text.strip_prefix('{') {
        let (key, rest) = inner.split_once('}').ok_or(ErrorKind::InvalidData)?;
        if key.is_empty() || key.contains(char::is_whitespace) {
            return Err(ErrorKind::InvalidData.into());
        }
        return Ok((Some(key), rest));
    }
    if let Some(rest) = text.strip_prefix('*') {
        return Ok((Some("*"), rest));
    }
    let mut end = 0;
    for (index, ch) in text.char_indices() {
        if ch.is_alphanumeric() || ch == '_' {
            end = index + ch.len_utf8();
        } else if end == 0 || end != index || !":.#$%&-+?<>~/".contains(ch) {
            break;
        }
    }
    let (key, rest) = text.split_at(end);
    // The token grammar above leaves only reserved Quarto cross-references
    // invalid for ASCII. Preserve old non-ASCII spellings for reconciliation.
    Ok(((!key.is_ascii() || valid_key(key)).then_some(key), rest))
}

// A bracketed key uses [@key, p. 45], a narrative key uses @key [p. 45].
// Keep only bounded labels and numbers. Other content is manuscript prose.
fn numeric_locator(rest: &str, bracketed: bool) -> Option<String> {
    let marker = if bracketed { ',' } else { '[' };
    let value = rest.trim_start().strip_prefix(marker)?.trim_start();
    let value = value.strip_prefix('{').unwrap_or(value).trim_start();
    // A comma need not introduce a locator. Bound lookahead before searching
    // so many annotations without a number cannot rescan the entire line.
    let label_len = value
        .as_bytes()
        .iter()
        .take(25)
        .position(u8::is_ascii_digit)?;
    let label = value[..label_len].trim_end().to_ascii_lowercase();
    if !matches!(
        label.as_str(),
        "" | "p."
            | "pp."
            | "page"
            | "pages"
            | "ch."
            | "chap."
            | "chaps."
            | "chapter"
            | "chapters"
            | "sec."
            | "secs."
            | "section"
            | "sections"
            | "\u{a7}"
            | "\u{a7}\u{a7}"
    ) {
        return None;
    }
    let number = value[label_len..]
        .split(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | '-' | '\u{2013}' | '\u{2014}'))
        .next()?;
    if number.len() > 64 || !number.ends_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    Some(if label.is_empty() {
        number.to_owned()
    } else {
        format!("{label} {number}")
    })
}
