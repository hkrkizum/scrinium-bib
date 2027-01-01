//! Longest contiguous matches with every occurrence eligible, including repeats.
use pdf_compare::analysis::Glyph;
use std::{collections::HashMap, ops::Range};

type Index = HashMap<char, Vec<usize>>;

#[derive(Default)]
struct Block {
    left: usize,
    right: usize,
    len: usize,
}

fn longest(text: &[Glyph], positions: &Index, a: Range<usize>, b: Range<usize>) -> Block {
    let mut best = Block::default();
    // State for a right-hand prefix is (last left prefix, equal suffix length).
    // Descending columns keep the previous row intact while processing one glyph.
    let mut suffix = vec![(0, 0); b.len() + 1];
    for i in a {
        let Some(indices) = positions.get(&text[i].0) else {
            continue;
        };
        let start = indices.partition_point(|&j| j < b.start);
        let end = indices.partition_point(|&j| j < b.end);
        for &j in indices[start..end].iter().rev() {
            let column = j - b.start;
            let (row, count) = suffix[column];
            let len = if row == i { count + 1 } else { 1 };
            suffix[column + 1] = (i + 1, len);
            let (left, right) = (i + 1 - len, j + 1 - len);
            // SequenceMatcher resolves ties by the first sequence, then the second.
            if len > best.len || (len == best.len && (left, right) < (best.left, best.right)) {
                best = Block { left, right, len };
            }
        }
    }
    best
}

/// Return aligned code point indices in reading order, without skipping popular symbols.
pub(super) fn pairs(text: &[Glyph], reference: &[Glyph]) -> Vec<(usize, usize)> {
    if text.iter().map(|b| b.0).eq(reference.iter().map(|b| b.0)) {
        return (0..text.len()).map(|i| (i, i)).collect();
    }
    let mut positions = Index::new();
    for (j, item) in reference.iter().enumerate() {
        positions.entry(item.0).or_default().push(j);
    }
    let mut ranges = vec![(0..text.len(), 0..reference.len())];
    let mut found = vec![];
    while let Some((a, b)) = ranges.pop() {
        let Block { left, right, len } = longest(text, &positions, a.clone(), b.clone());
        if len == 0 {
            continue;
        }
        found.extend((0..len).map(|k| (left + k, right + k)));
        if a.start < left && b.start < right {
            ranges.push((a.start..left, b.start..right));
        }
        if left + len < a.end && right + len < b.end {
            ranges.push((left + len..a.end, right + len..b.end));
        }
    }
    found.sort_unstable();
    found
}
