//! Fold search terms and retain original scalar positions for PDF selections.
//! A form feed separates independent columns, never a word boundary.
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

fn cjk(ch: char) -> bool {
    matches!(ch, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
}

fn fold(source: &str, join: bool, map: bool) -> (String, Vec<Range<usize>>) {
    let mut folded = String::new();
    let mut offsets = Vec::new();
    let mut pos = 0;
    let mut space = None;
    let mut newline = false;
    let mut soft = false;
    for cluster in source.graphemes(true) {
        let start = pos;
        pos += cluster.chars().count();
        let Some(ch) = cluster.chars().next() else {
            continue;
        };
        if ch == '\u{c}' {
            folded.push(ch);
            if map {
                offsets.push(start..pos);
            }
            space = None;
            newline = false;
            soft = false;
            continue;
        }
        if ch.is_whitespace() {
            if !folded.is_empty() && !folded.ends_with('\u{c}') {
                space.get_or_insert(start);
                newline |= matches!(ch, '\n' | '\r');
            }
            continue;
        }
        if ch == '\u{ad}' {
            soft = true;
            continue;
        }
        if let Some(from) = space.take() {
            if newline && folded.ends_with('-') && ch.is_alphabetic() {
                if join {
                    folded.pop();
                    offsets.pop();
                }
            } else if !(newline
                && (soft || (folded.ends_with(cjk) && cluster.nfkc().next().is_some_and(cjk))))
            {
                folded.push(' ');
                if map {
                    offsets.push(from..start);
                }
            }
            newline = false;
        }
        soft = false;
        for c in cluster.nfkc().flat_map(char::to_lowercase) {
            if map {
                offsets.extend(std::iter::repeat_n(start..pos, c.len_utf8()));
            }
            folded.push(c);
        }
    }
    (folded, offsets)
}

pub(super) fn query(term: &str) -> String {
    fold(term, false, false).0
}

pub(super) fn projection(page: &str) -> String {
    let mut text = query(page);
    if text.trim().is_empty() {
        return String::new();
    }
    if page.contains('-') && page.contains(['\n', '\r']) {
        let joined = fold(page, true, false).0;
        if text != joined {
            text.push('\u{c}');
            text.push_str(&joined);
        }
    }
    text
}

pub(super) fn matches(page: &str, term: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    for join in [false, true] {
        let (folded, offsets) = fold(page, join, true);
        for (index, _) in folded.match_indices(term) {
            found.push(offsets[index].start..offsets[index + term.len() - 1].end);
        }
        if !page.contains('-') || !page.contains(['\n', '\r']) {
            break;
        }
    }
    found.sort_by_key(|r| (r.start, r.end));
    found.dedup();
    found
}
