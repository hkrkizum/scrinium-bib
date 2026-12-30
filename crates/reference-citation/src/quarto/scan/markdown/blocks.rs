//! A four-space code indent is relative to an enclosing list item or quote.
//! Keep the required prefixes, not a copy of the manuscript or an expanded AST.

use crate::quarto::scan::limits::{MAX_KEY_BYTES, MAX_REFERENCES};
use std::io::{self, ErrorKind};

enum Prefix {
    List(usize),
    Quote,
}

#[derive(Default)]
pub(super) struct Blocks {
    stack: Vec<Prefix>,
    pub(super) examples: std::collections::HashSet<String>,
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
            let count = run(text, marker);
            if matched == self.stack.len()
                && indent < 4
                && count >= size
                && text[count..].trim().is_empty()
            {
                self.fence = None;
            }
            return Ok(None);
        }
        // Pandoc allows a paragraph to continue without its list or quote
        // prefix until a blank line or the start of a new block.
        self.stack.truncate(matched);
        while indent < 4 {
            if text.starts_with('>') {
                self.stack.push(Prefix::Quote);
                (indent, text) = quote(text);
            } else if let Some(rest) = continuation(text) {
                // Notes, definitions and examples use the next tab stop,
                // independent of the marker's (possibly long) label.
                if let Some((label, _)) = text.strip_prefix("(@").and_then(|s| s.split_once(')')) {
                    if self.examples.len() >= MAX_REFERENCES || label.len() > MAX_KEY_BYTES {
                        return Err(ErrorKind::FileTooLarge.into());
                    }
                    self.examples.insert(label.to_owned());
                }
                self.stack.push(Prefix::List(4));
                text = rest.trim_start();
                indent = 0;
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
            let count = run(text, marker);
            if count >= 3 && (marker == '~' || !text[count..].contains(marker)) {
                self.fence = Some((marker, count));
                return Ok(None);
            }
        }
        // A heading does not start a paragraph. An immediately following
        // indented line can be code even without an intervening blank.
        let marks = run(text, '#');
        let heading = (1..=6).contains(&marks)
            && (text.len() == marks || text[marks..].starts_with([' ', '\t']));
        self.paragraph = continued || !heading;
        Ok(Some(text))
    }
}

pub(super) fn run(text: &str, marker: char) -> usize {
    text.chars().take_while(|&ch| ch == marker).count()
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
        let end = if text.starts_with('(') {
            text.find(')')?
        } else {
            text.find(['.', ')'])?
        };
        let token = text[..end].trim_start_matches('(');
        let decimal = (1..=9).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_digit());
        let letter = token.len() == 1 && token.as_bytes()[0].is_ascii_alphabetic();
        let roman = (2..=15).contains(&token.len())
            && token
                .bytes()
                .all(|b| b"ivxlcdm".contains(&b.to_ascii_lowercase()));
        if !(token == "#" || decimal || letter || roman) {
            return None;
        }
        // "A. Initial" is ordinary prose. Pandoc requires two spaces
        // after a capital letter followed by a period.
        if letter
            && token.as_bytes()[0].is_ascii_uppercase()
            && text[end..].starts_with(". ")
            && !text[end + 2..].starts_with([' ', '\t'])
        {
            return None;
        }
        end + 1
    };
    (text.len() == width || text[width..].starts_with([' ', '\t'])).then_some(width)
}

// Pandoc consumes a four-column continuation after a paragraph break.
// Never treat a fenced div or an ordinary link definition as a list item.
fn continuation(text: &str) -> Option<&str> {
    if let Some(note) = text.strip_prefix("[^") {
        let (label, rest) = note.split_once("]:")?;
        return (!label.is_empty() && !label.contains(char::is_whitespace)).then_some(rest);
    }
    let rest = if let Some(example) = text.strip_prefix("(@") {
        let (label, rest) = example.split_once(')')?;
        if label.contains(char::is_whitespace) {
            return None;
        }
        rest
    } else {
        text.strip_prefix([':', '~'])?
    };
    rest.starts_with([' ', '\t']).then_some(rest)
}
