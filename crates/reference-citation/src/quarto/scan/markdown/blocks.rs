//! A four-space code indent is relative to an enclosing list item or quote.
//! Keep the required prefixes, not a copy of the manuscript or an expanded AST.

use std::io::{self, ErrorKind};

enum Prefix {
    List(usize),
    Quote,
}

#[derive(Default)]
pub(super) struct Blocks {
    stack: Vec<Prefix>,
    paragraph: bool,
    fence: Option<(char, usize)>,
}

impl Blocks {
    pub(super) fn unfinished(&self) -> bool {
        self.fence.is_some()
    }

    /// Return just the text to scan, or no text for a blank or literal line.
    pub(super) fn prose<'a>(&mut self, line: &'a str) -> io::Result<Option<&'a str>> {
        let (mut indent, mut text) = spaces(line);
        let mut continued = std::mem::take(&mut self.paragraph);
        let mut matched = 0;
        for prefix in &self.stack {
            if text.is_empty() {
                // Blank lines can separate paragraphs inside one list item.
                return Ok(None);
            }
            match prefix {
                Prefix::List(width) if indent >= *width => indent -= width,
                Prefix::Quote if indent < 4 && text.starts_with('>') => {
                    (indent, text) = quote(text);
                }
                _ => break,
            }
            matched += 1;
        }
        if let Some((marker, size)) = self.fence {
            let count = super::run(text, marker);
            if matched == self.stack.len()
                && indent < 4
                && count >= size
                && text[count..].trim().is_empty()
            {
                self.fence = None;
            }
            return Ok(None);
        }
        if matched < self.stack.len() {
            self.stack.truncate(matched);
            continued = false;
        }
        while indent < 4 {
            if text.starts_with('>') {
                self.stack.push(Prefix::Quote);
                (indent, text) = quote(text);
            } else if let Some(marker) = list_marker(text) {
                let (gap, rest) = spaces(&text[marker..]);
                // Five spaces after the marker start a code block in the item.
                let padding = if gap > 4 { 1 } else { gap.max(1) };
                self.stack.push(Prefix::List(indent + marker + padding));
                indent = gap.saturating_sub(padding);
                text = rest;
            } else {
                break;
            }
            if self.stack.len() > 64 {
                return Err(ErrorKind::InvalidData.into());
            }
            continued = false;
        }
        if text.is_empty() || (indent >= 4 && !continued) {
            return Ok(None);
        }
        if let Some(marker @ ('`' | '~')) = text.chars().next() {
            let count = super::run(text, marker);
            if count >= 3 && (marker == '~' || !text[count..].contains(marker)) {
                self.fence = Some((marker, count));
                return Ok(None);
            }
        }
        // A paragraph can continue with indentation without a preceding blank.
        self.paragraph = true;
        Ok(Some(text))
    }
}

fn spaces(text: &str) -> (usize, &str) {
    let mut width = 0;
    for (index, ch) in text.bytes().enumerate() {
        match ch {
            b' ' => width += 1,
            b'\t' => width += 4 - width % 4,
            _ => return (width, &text[index..]),
        }
    }
    (width, "")
}

fn quote(text: &str) -> (usize, &str) {
    let (width, rest) = spaces(&text[1..]);
    (width.saturating_sub(1), rest)
}

fn list_marker(text: &str) -> Option<usize> {
    let width = if text.starts_with(['-', '+', '*']) {
        1
    } else {
        let end = text.find(['.', ')'])?;
        let token = &text[..end];
        if !(token == "#" || (1..=9).contains(&end) && token.bytes().all(|b| b.is_ascii_digit())) {
            return None;
        }
        end + 1
    };
    (text.len() == width || text[width..].starts_with([' ', '\t'])).then_some(width)
}
