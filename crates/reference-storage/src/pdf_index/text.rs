//! Fold search terms and retain original scalar positions for PDF selections.
//! A form feed separates independent columns, never a word boundary.
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

use reference_domain::pdf_text::{Flow, Segment, needs_joined};

fn fold(source: &str, join: bool, map: bool) -> (String, Vec<Range<usize>>) {
    let mut folded = String::new();
    let mut offsets = Vec::new();
    let mut pos = 0;
    let mut flow = Flow::new(join);
    for cluster in source.graphemes(true) {
        let start = pos;
        pos += cluster.chars().count();
        let Some(ch) = cluster.chars().next() else {
            continue;
        };
        match flow.visit(start, ch, folded.chars().next_back(), || {
            cluster.nfkc().next()
        }) {
            Segment::Skip => continue,
            Segment::Append => {}
            Segment::RemoveHyphen => {
                folded.pop();
                offsets.pop();
            }
            Segment::Space(from) => {
                folded.push(' ');
                if map {
                    offsets.push(from..start);
                }
            }
        }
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
    if needs_joined(page) {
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
        if !needs_joined(page) {
            break;
        }
    }
    found.sort_by_key(|r| (r.start, r.end));
    found.dedup();
    found
}
