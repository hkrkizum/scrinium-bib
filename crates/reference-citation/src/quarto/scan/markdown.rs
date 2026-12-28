//! A source-position preserving subset of Pandoc's Markdown citation syntax.

use super::super::valid_key;
use std::io::{self, ErrorKind};

#[derive(Default)]
pub(super) struct Document {
    fence: Option<(char, usize)>,
    ticks: usize,
    comment: bool,
    include: bool,
}

impl Document {
    pub(super) fn finish(&self) -> io::Result<()> {
        if self.fence.is_some() || self.comment || self.ticks > 0 || self.include {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(())
    }

    fn block(&mut self, line: &str) -> bool {
        if self.comment || self.ticks > 0 {
            return false;
        }
        if line.starts_with("    ") || line.starts_with('\t') {
            return true;
        }
        let mut text = line.trim_start();
        while let Some(inner) = text.strip_prefix('>') {
            text = inner.trim_start();
        }
        let Some(marker @ ('`' | '~')) = text.chars().next() else {
            return self.fence.is_some();
        };
        let count = run(text, marker);
        if let Some((opening, size)) = self.fence {
            if marker == opening && count >= size && text[count..].trim().is_empty() {
                self.fence = None;
            }
            return true;
        }
        if count >= 3 && (marker == '~' || !text[count..].contains(marker)) {
            self.fence = Some((marker, count));
            return true;
        }
        false
    }

    pub(super) fn scan(
        &mut self,
        line: &str,
        mut emit: impl FnMut(&str) -> io::Result<()>,
    ) -> io::Result<()> {
        if self.block(line) {
            return Ok(());
        }
        let mut text = line;
        while let Some(ch) = text.chars().next() {
            if self.comment {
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
            } else if ch == '@' && boundary(&line[..line.len() - text.len()]) {
                let (key, rest) = citation(&text[1..])?;
                if let Some(key) = key {
                    emit(key)?;
                }
                text = rest;
            } else {
                text = &text[ch.len_utf8()..];
            }
        }
        Ok(())
    }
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
