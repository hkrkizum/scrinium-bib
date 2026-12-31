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
    raw: Option<&'static str>,
    skip: usize,
    display_math: bool,
    bracket: Option<Group>,
    pending_locator: bool,
    uncertain: Option<usize>,
}

#[derive(Default)]
struct Group {
    cited_on: Option<usize>,
    seen: bool,
    continues: bool,
}

// An example number can precede its definition. Collect its label using
// the same block rules, so fenced code never declares a real example.
pub(super) fn body(
    text: &str,
    start: usize,
    mut emit: impl FnMut(usize, &str, bool, Option<String>) -> io::Result<()>,
) -> Result<(), Option<usize>> {
    let lines = || {
        // Keep the unconsumed source available for bounded locator lookahead,
        // without advancing the cursor used for line numbers and Markdown.
        let mut tail = text;
        text.split_inclusive('\n')
            .map(move |line| {
                tail = &tail[line.len()..];
                (line.trim_end_matches(['\n', '\r']), tail)
            })
            .enumerate()
            .skip(start)
    };
    let mut document = Document::default();
    if text.contains("(@") {
        let mut index = Document::default();
        for (_, (line, tail)) in lines() {
            if index.line(0, line, tail, |_, _, _| Ok(())).is_err() {
                break;
            }
        }
        document.blocks.examples = index.blocks.examples;
    }
    for (index, (line, tail)) in lines() {
        document
            .line(index + 1, line, tail, |key, fresh, locator| {
                emit(index + 1, key, fresh, locator)
            })
            .map_err(|_| Some(index + 1))?;
    }
    document.finish().map_err(|_| document.problem_line())
}

impl Document {
    fn problem_line(&self) -> Option<usize> {
        self.uncertain.or_else(|| self.bracket.as_ref()?.cited_on)
    }

    fn end_group_without_close(&mut self) {
        self.uncertain = self.problem_line();
        self.bracket = None;
    }

    pub(super) fn finish(&self) -> io::Result<()> {
        if self.blocks.unfinished()
            || self.comment
            || self.ticks > 0
            || self.raw.is_some()
            || self.include
            || self.display_math
            || self.problem_line().is_some()
        {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(())
    }

    pub(super) fn scan(
        &mut self,
        line: &str,
        emit: impl FnMut(&str, bool, Option<String>) -> io::Result<()>,
    ) -> io::Result<()> {
        self.line(0, line, "", emit)
    }

    fn line(
        &mut self,
        number: usize,
        line: &str,
        tail: &str,
        mut emit: impl FnMut(&str, bool, Option<String>) -> io::Result<()>,
    ) -> io::Result<()> {
        // Only a direct continuation of a narrative citation can start a
        // locator. Check the raw line before removing list and quote prefixes.
        let mut locator =
            std::mem::take(&mut self.pending_locator) && line.trim_start().starts_with('[');
        if line.trim().is_empty() {
            self.end_group_without_close();
        }
        let line = if self.skip != 0 {
            line.get(std::mem::take(&mut self.skip)..)
                .ok_or(ErrorKind::InvalidData)?
        } else if self.comment || self.ticks > 0 || self.display_math || self.raw.is_some() {
            line
        } else if let Some(prose) = self.blocks.prose(line)? {
            prose
        } else {
            return Ok(());
        };
        let mut text = line;
        let marks = blocks::run(line, '#');
        let heading = (1..=6).contains(&marks) && line[marks..].starts_with([' ', '\t']);
        let mut last_key = None;
        while let Some(ch) = text.chars().next() {
            let prefix = &line[..line.len() - text.len()];
            let following = locator;
            if !ch.is_whitespace() {
                locator = false;
            }
            if let Some(end) = self.raw {
                let Some(pos) = text
                    .as_bytes()
                    .windows(end.len())
                    .position(|bytes| bytes.eq_ignore_ascii_case(end.as_bytes()))
                else {
                    break;
                };
                text = &text[pos + end.len()..];
                self.raw = None;
            } else if self.display_math {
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
                let ticks = blocks::run(text, ch);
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
            } else if ch == '$' && !text[1..].starts_with(char::is_whitespace) {
                if let Some(rest) = inline_math(&text[1..]) {
                    text = rest;
                } else if !text[1..].contains('$')
                    && !text[1..].is_empty()
                    && let Some(next) = tail.lines().next()
                    && let Some(rest) = inline_math(next)
                {
                    self.skip = next.len() - rest.len();
                    break;
                } else {
                    text = &text[1..];
                }
            } else if ch == '<'
                && let Some(rest) = autolink(&text[1..])
            {
                text = rest;
            } else if ch == '<'
                && let Some((after, raw)) = html_tag(text)
            {
                self.raw = raw;
                text = after;
            } else if ch == 'h' && (text.starts_with("https://") || text.starts_with("http://")) {
                text = text
                    .trim_start_matches(|c: char| !c.is_whitespace() && !matches!(c, '[' | ']'));
            } else if ch == '{'
                && (prefix.ends_with([']', ')', '`'])
                    || (heading && prefix.ends_with(char::is_whitespace)))
                && let Some(rest) = attributes(text, heading && !prefix.ends_with([']', ')', '`']))?
            {
                text = rest;
            } else if ch == '[' {
                self.end_group_without_close();
                self.bracket = Some(Group {
                    cited_on: None,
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
            } else if ch == '@'
                && (boundary(prefix, last_key)
                    || (text.starts_with("@{") && prefix.ends_with(['-', '+'])))
            {
                let (key, rest) = citation(&text[1..])?;
                if let Some(key) = key
                    && (self.bracket.is_some() || !self.blocks.examples.contains(key))
                {
                    // Quarto 1 and q2 can link different works for [@a-@b].
                    // Retain both observations and the rest of the source, but
                    // require a semicolon before certifying this group.
                    if self.bracket.is_some()
                        && prefix
                            .strip_suffix('-')
                            .is_some_and(|before| last_key == Some(before.len()))
                    {
                        self.uncertain.get_or_insert(number);
                    }
                    last_key = Some(line.len() - rest.len());
                    let fresh = if key == "*" {
                        false
                    } else if let Some(group) = &mut self.bracket {
                        group.cited_on.get_or_insert(number);
                        group.seen = true;
                        !std::mem::take(&mut group.continues)
                    } else {
                        locator = true;
                        true
                    };
                    let page =
                        numeric_locator(rest, tail, self.bracket.is_some()).unwrap_or_else(|_| {
                            // Keep the observed key, never a partially parsed page.
                            self.uncertain.get_or_insert(number);
                            None
                        });
                    emit(key, fresh, page)?;
                }
                text = rest;
            } else {
                text = &text[ch.len_utf8()..];
            }
        }
        self.pending_locator = locator && !tail.is_empty();
        Ok(())
    }
}

// Only consume an unambiguous closing delimiter. A price such as "$5"
// followed by a citation must not hide the remainder of the paragraph.
fn inline_math(after: &str) -> Option<&str> {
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

// Ignore attributes without losing Markdown in ordinary element bodies.
// Pandoc treats raw preformatted and executable blocks as literal text.
fn html_tag(text: &str) -> Option<(&str, Option<&'static str>)> {
    let body = text.strip_prefix('<')?;
    // Keep malformed nested angle brackets from rescanning the full line.
    let head = &body[..body.floor_char_boundary(4096)];
    let tag = head
        .trim_start_matches('/')
        .split([' ', '\t', '>', '/'])
        .next()?;
    if !tag.starts_with(|c: char| c.is_ascii_alphabetic())
        || !tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    let mut quoted = None;
    for (i, ch) in head.char_indices() {
        if let Some(mark) = quoted {
            if ch == mark {
                quoted = None;
            }
        } else if matches!(ch, '\'' | '"') {
            quoted = Some(ch);
        } else if ch == '<' {
            return None;
        } else if ch == '>' {
            let raw = if body.starts_with('/') || body[..i].ends_with('/') {
                None
            } else {
                ["</pre>", "</script>", "</style>", "</textarea>"]
                    .into_iter()
                    .find(|end| tag.eq_ignore_ascii_case(&end[2..end.len() - 1]))
            };
            return Some((&body[i + 1..], raw));
        }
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

// Attribute values are not Markdown. Only skip a complete attribute block
// in an attribute position. A quoted brace need not end the block.
fn attributes(text: &str, trailing: bool) -> io::Result<Option<&str>> {
    let mut quote = None;
    let mut value = false;
    let mut chars = text[1..].chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if quote == Some(c) {
            quote = None;
        } else if quote.is_none() {
            match c {
                '=' => value = true,
                '"' | '\'' if value => quote = Some(c),
                '{' => return Ok(None),
                '}' => {
                    let rest = chars.as_str();
                    return Ok((value && (!trailing || rest.trim().is_empty())).then_some(rest));
                }
                _ => {}
            }
        }
    }
    if value {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(None)
}

// A hyphen in -@key suppresses the author, not the citation. An email
// local-part before the marker is not a citation boundary. URLs are skipped earlier.
fn boundary(prefix: &str, last_key: Option<usize>) -> bool {
    if let Some(before) = prefix.strip_suffix('+') {
        return last_key == Some(before.len())
            || before.is_empty()
            || before.ends_with(char::is_whitespace);
    }
    let before = prefix.strip_suffix('-').unwrap_or(prefix);
    last_key == Some(before.len())
        || !before.ends_with(|ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '@'))
}

pub(super) fn citation(text: &str) -> io::Result<(Option<&str>, &str)> {
    if let Some(inner) = text.strip_prefix('{') {
        let (key, rest) = inner.split_once('}').ok_or(ErrorKind::InvalidData)?;
        if key.is_empty() || key.contains(char::is_whitespace) {
            return Err(ErrorKind::InvalidData.into());
        }
        return Ok((
            Some(super::super::unlabel(key).ok_or(ErrorKind::InvalidData)?),
            rest,
        ));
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
    // In a bare Pandoc key the second dash starts prose. Do not certify a
    // citation whose supposed private label would appear in the manuscript.
    if rest.starts_with("--") && reference_domain::citation_token(key).is_some() {
        return Err(ErrorKind::InvalidData.into());
    }
    // The token grammar above leaves only reserved Quarto cross-references
    // invalid for ASCII. Preserve old non-ASCII spellings for reconciliation.
    Ok(((!key.is_ascii() || valid_key(key)).then_some(key), rest))
}

// A bracketed key uses [@key, p. 45], a narrative key uses @key [p. 45].
// Keep only bounded labels and numbers. Other content is manuscript prose.
fn numeric_locator(rest: &str, tail: &str, bracketed: bool) -> io::Result<Option<String>> {
    const LOOKAHEAD: usize = 1024;
    let prefix = &rest[..rest.floor_char_boundary(LOOKAHEAD)];
    if prefix.contains([']', ';']) || rest.len() >= LOOKAHEAD || tail.is_empty() {
        return parse_locator(prefix, bracketed);
    }
    // Do not concatenate arbitrary paragraphs or split the document into an
    // unbounded vector. A blank line terminates a Markdown paragraph.
    let mut group = prefix.to_owned();
    for line in tail[..tail.floor_char_boundary(LOOKAHEAD - rest.len())].lines() {
        if line.trim().is_empty() {
            break;
        }
        group.push(' ');
        group.push_str(line);
        if line.contains([']', ';']) {
            break;
        }
    }
    parse_locator(&group, bracketed)
}

fn parse_locator(rest: &str, bracketed: bool) -> io::Result<Option<String>> {
    let Some((label, mut rest)) = locator_start(rest, bracketed) else {
        return Ok(None);
    };
    // A number at the edge of the scan window could be just the start of
    // a longer list. Do not mark that citation as completely checked.
    if !rest.contains([']', ';']) {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut result = label;
    loop {
        let end = rest
            .find(|c: char| {
                !c.is_ascii_digit() && !matches!(c, '.' | '-' | '\u{2013}' | '\u{2014}')
            })
            .unwrap_or(rest.len());
        let number = &rest[..end];
        if !number.ends_with(|c: char| c.is_ascii_digit()) {
            return Ok(None);
        }
        if result.len() + usize::from(!result.is_empty()) + number.len() > 128 {
            return Err(ErrorKind::InvalidData.into());
        }
        if !result.is_empty() {
            result.push(' ');
        }
        result.push_str(number);
        let Some(more) = rest[end..].trim_start().strip_prefix(',') else {
            break;
        };
        rest = more.trim_start();
        if !rest.starts_with(|c: char| c.is_ascii_digit()) {
            break;
        }
        result.push(',');
    }
    Ok(Some(result))
}

fn locator_start(rest: &str, bracketed: bool) -> Option<(String, &str)> {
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
    Some((label, &value[label_len..]))
}
