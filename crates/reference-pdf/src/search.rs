//! Search a PDF text layer while preserving the original copy range.
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

fn cjk(ch: char) -> bool {
    matches!(ch, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
}

fn fold(source: &str, join_hyphens: bool) -> (String, Vec<usize>) {
    let mut folded = String::new();
    let mut original = Vec::new();
    let mut space = None;
    let mut newline = false;
    for (index, cluster) in source.grapheme_indices(true) {
        let Some(ch) = cluster.chars().next() else {
            continue;
        };
        if ch == '\u{c}' {
            original.push(index);
            folded.push(ch);
            space = None;
            newline = false;
            continue;
        }
        if ch.is_whitespace() {
            if !folded.is_empty() && !folded.ends_with('\u{c}') {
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
                    || (folded.ends_with(cjk) && cluster.nfkc().next().is_some_and(cjk)));
            if hyphen && join_hyphens {
                folded.pop();
                original.pop();
            } else if !hyphen && !join {
                original.push(start);
                folded.push(' ');
            }
            newline = false;
        }
        // A halfwidth kana and its voicing mark are one grapheme even though
        // the latter does not have a combining character category.
        for c in cluster.nfkc().flat_map(char::to_lowercase) {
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
            let cluster = text.get(end..)?.graphemes(true).next()?;
            if first.as_ref().is_none_or(|range| start < range.start) {
                first = Some(start..end + cluster.len());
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
