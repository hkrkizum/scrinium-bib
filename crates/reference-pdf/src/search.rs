//! Search a PDF text layer while preserving the original copy range.
use std::ops::Range;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

fn cjk(ch: char) -> bool {
    matches!(ch, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
}

fn fold(source: &str, join_hyphens: bool) -> (String, Vec<usize>) {
    let mut folded = String::new();
    let mut original = Vec::new();
    let mut space = None;
    let mut newline = false;
    let mut chars = source.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        if ch.is_whitespace() {
            if !folded.is_empty() {
                space.get_or_insert(index);
                newline |= matches!(ch, '\n' | '\r');
            }
            continue;
        }
        if ch == '\u{ad}' {
            continue;
        }
        if let Some(start) = space.take() {
            let hyphen = newline && folded.ends_with('-') && ch.is_alphabetic();
            let join = newline
                && ((source[..start].ends_with('\u{ad}') && ch.is_alphabetic())
                    || (folded.ends_with(cjk) && cjk(ch)));
            if hyphen && join_hyphens {
                folded.pop();
                original.pop();
            } else if !hyphen && !join {
                original.push(start);
                folded.push(' ');
            }
            newline = false;
        }
        // Compose base characters with their accents before matching.
        while chars.next_if(|(_, c)| is_combining_mark(*c)).is_some() {}
        let end = chars.peek().map_or(source.len(), |&(i, _)| i);
        for c in source[index..end].nfkc().flat_map(char::to_lowercase) {
            original.extend(std::iter::repeat_n(index, c.len_utf8()));
            folded.push(c);
        }
    }
    (folded, original)
}

/// Return an original UTF-8 byte range for a case-insensitive PDF phrase.
/// Line-wrapped hyphens can be literal punctuation or discretionary breaks.
pub fn matched_text(text: &str, term: &str) -> Option<Range<usize>> {
    if term.trim().is_empty() {
        return None;
    }
    let needle = fold(term, false).0;
    if needle.is_empty() {
        return None;
    }
    let mut first: Option<Range<usize>> = None;
    for join in [false, true] {
        let (folded, offsets) = fold(text, join);
        if let Some(i) = folded.find(&needle) {
            let start = *offsets.get(i)?;
            let end = *offsets.get(i + needle.len() - 1)?;
            let mut chars = text.get(end..)?.chars();
            let base = chars.next()?.len_utf8();
            let marks = chars
                .take_while(|ch| is_combining_mark(*ch))
                .map(char::len_utf8)
                .sum::<usize>();
            if first.as_ref().is_none_or(|range| start < range.start) {
                first = Some(start..end + base + marks);
            }
            if start == 0 {
                break;
            }
        }
        if !text.contains('-') || !text.contains(['\n', '\r']) {
            break;
        }
    }
    first
}
