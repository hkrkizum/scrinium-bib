//! Search an immutable manuscript in original UTF-8 coordinates.
use std::{collections::HashMap, ops::Range};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

pub(super) type Hit = (usize, Range<usize>);
type Index = HashMap<String, Vec<Hit>>;
const LIMIT: usize = 10_000;

#[derive(Default)]
pub(super) struct Results {
    entries: Vec<Hit>,
    cursor: Option<usize>,
    more: bool,
}

impl Results {
    pub(super) fn search<'a>(
        paragraphs: impl IntoIterator<Item = &'a str>,
        keys: &Index,
        query: &str,
    ) -> Self {
        let mut result = Self::default();
        let query = query.trim();
        if query.is_empty() {
            return result;
        }
        if let Some(key) = query.strip_prefix('@') {
            // Project keys are case-sensitive. A group is one location for each key.
            let token = key
                .strip_prefix('{')
                .and_then(|s| s.strip_suffix('}'))
                .unwrap_or(key);
            if let Some(sites) =
                reference_citation::quarto::unlabel(token).and_then(|id| keys.get(id))
            {
                result.entries.clone_from(sites);
            }
            return result;
        }
        let pattern = fold(query);
        for (n, text) in paragraphs.into_iter().enumerate() {
            if text.is_empty() {
                continue;
            }
            let folded = fold(text);
            // Normalization can merge code points or expand a ligature. Only
            // return whole original graphemes. Scan as far as each match so a
            // large paragraph needs no table of all of its byte offsets.
            let mut boundaries = text
                .grapheme_indices(true)
                .scan(0, |pos, (i, cluster)| {
                    let start = *pos;
                    *pos += normalized(cluster).map(char::len_utf8).sum::<usize>();
                    Some((start, i))
                })
                .chain(std::iter::once((folded.len(), text.len())))
                .peekable();
            let mut original = |offset: usize| {
                while boundaries.next_if(|(folded, _)| *folded < offset).is_some() {}
                boundaries
                    .peek()
                    .and_then(|(pos, byte)| (*pos == offset).then_some(*byte))
            };
            for (offset, _) in folded.match_indices(&pattern) {
                let (Some(start), Some(end)) = (original(offset), original(offset + pattern.len()))
                else {
                    continue;
                };
                if result.entries.len() >= LIMIT {
                    result.more = true;
                    return result;
                }
                result.entries.push((n, start..end));
            }
        }
        result
    }

    pub(super) fn position(&self) -> (usize, usize, bool) {
        (
            self.cursor.map_or(0, |n| n + 1),
            self.entries.len(),
            self.more,
        )
    }

    pub(super) fn active(&self) -> Option<Hit> {
        self.entries.get(self.cursor?).cloned()
    }

    pub(super) fn step(&mut self, backwards: bool) -> Option<Hit> {
        let last = self.entries.len().checked_sub(1)?;
        self.cursor = Some(match (backwards, self.cursor) {
            (true, Some(index)) if index > 0 => index - 1,
            (true, _) => last,
            (false, Some(index)) if index < last => index + 1,
            (false, _) => 0,
        });
        self.active()
    }
}

fn normalized(text: &str) -> impl Iterator<Item = char> {
    text.nfkc().flat_map(char::to_lowercase)
}

fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    normalized(text).collect()
}

pub(super) fn unused(keys: &[String], index: &Index) -> Vec<String> {
    keys.iter()
        .filter(|key| !index.contains_key(*key))
        .cloned()
        .collect()
}

/// Choose the final differing paragraph, or the nearest remaining one on deletion.
pub(super) fn change(old: &[u64], new: &[u64]) -> Option<usize> {
    if old == new || new.is_empty() {
        return None;
    }
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let end = new.len() - suffix;
    Some(if end > prefix {
        end - 1
    } else {
        prefix.min(new.len() - 1)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_keeps_byte_offsets_and_wraps_in_both_directions() {
        let paragraphs = ["\u{65e5} Alpha ALPHA", "alpha"];
        let mut results = Results::search(paragraphs, &HashMap::new(), "Alpha");
        assert_eq!(results.position(), (0, 3, false));
        assert_eq!(results.step(false), Some((0, 4..9)));
        assert_eq!(results.step(false), Some((0, 10..15)));
        assert_eq!(results.step(false), Some((1, 0..5)));
        assert_eq!(results.step(false), Some((0, 4..9)));
        assert_eq!(results.step(true), Some((1, 0..5)));
        assert_eq!(results.position(), (3, 3, false));
        let mut jp = Results::search(paragraphs, &HashMap::new(), "\u{65e5}");
        assert_eq!(jp.step(true), Some((0, 0..3)));
    }

    #[test]
    fn case_folding_tracks_original_utf8_even_when_a_character_expands() {
        let line = "\u{130} \u{212a}\u{00d6}LN";
        let mut matches = Results::search([line], &HashMap::new(), "k\u{00f6}ln");
        assert_eq!(matches.step(true), Some((0, 3..line.len())));
    }

    #[test]
    fn matches_compatibility_forms_and_selects_whole_original_clusters() {
        let line = "a\u{ff23}\u{ff33}\u{ff2c} \u{304b}\u{3099} \u{ff76}\u{ff9e} o\u{fb03}ce!";
        let keys = HashMap::new();
        for (term, raw) in [
            ("csl", "\u{ff23}\u{ff33}\u{ff2c}"),
            ("\u{304c}", "\u{304b}\u{3099}"),
            ("\u{30ac}", "\u{ff76}\u{ff9e}"),
            ("OFFICE", "o\u{fb03}ce"),
        ] {
            let mut result = Results::search([line], &keys, term);
            let hit = result.step(false).and_then(|(_, range)| line.get(range));
            assert_eq!(hit, Some(raw));
            assert_eq!(
                Results::search([term], &keys, raw).position(),
                (0, 1, false)
            );
        }
        for partial in ["\u{304b}", "\u{30ab}"] {
            assert!(
                Results::search([line], &keys, partial)
                    .step(false)
                    .is_none()
            );
        }
        let sites = HashMap::from([("CSL".to_owned(), vec![(0, 1..10)])]);
        assert_eq!(
            Results::search([line], &sites, "@\u{ff23}\u{ff33}\u{ff2c}").step(false),
            None
        );
    }

    #[test]
    fn reverse_search_uses_project_keys_even_with_identical_numbers() {
        let keys = HashMap::from([
            ("A".to_owned(), vec![(0, 0..3), (0, 5..11)]),
            ("a".to_owned(), vec![(0, 5..11)]),
        ]);
        let paragraphs = ["(1), (1, 2)", "@A"];
        let mut a = Results::search(paragraphs, &keys, "@A");
        assert_eq!(a.step(true), Some((0, 5..11)));
        assert_eq!(a.step(true), Some((0, 0..3)));
        assert_eq!(
            Results::search(paragraphs, &keys, "@a").position(),
            (0, 1, false)
        );
        assert_eq!(Results::search(paragraphs, &keys, "@B").step(true), None);
        let library = ["a", "B", "A", "C"].map(String::from);
        assert_eq!(unused(&library, &keys), ["B", "C"]);
    }

    #[test]
    fn reverse_lookup_ignores_changed_labels_but_never_searches_by_label_alone() {
        let id = "rsehp42w6ebgxhjaw7z3sc5xfbm";
        let keys = HashMap::from([(id.to_owned(), vec![(0, 0..3), (0, 5..8)])]);
        let text = ["(1), (1)"];
        for query in [
            format!("@{id}"),
            format!("@{id}--Yamada-2026"),
            format!("@{{{id}--\u{5c71}\u{7530}}}"),
        ] {
            assert_eq!(
                Results::search(text, &keys, &query).position(),
                (0, 2, false)
            );
        }
        for query in [
            format!("@{id}--"),
            format!("@{{{id}--Yamada"),
            "@Yamada".into(),
        ] {
            assert_eq!(
                Results::search(text, &keys, &query).position(),
                (0, 0, false)
            );
        }
    }

    #[test]
    fn empty_or_very_frequent_queries_do_not_expand_memory_unboundedly() {
        let text = "x".repeat(LIMIT + 1);
        let keys = HashMap::new();
        assert_eq!(
            Results::search([text.as_str()], &keys, " ").step(true),
            None
        );
        assert_eq!(
            Results::search([text.as_str()], &keys, "x").position(),
            (0, LIMIT, true)
        );
    }

    #[test]
    fn follow_uses_the_last_changed_paragraph_and_handles_insertions_and_deletions() {
        assert_eq!(change(&[1, 2, 3], &[1, 2, 3]), None);
        assert_eq!(change(&[1, 2, 3], &[1, 4, 5, 2, 3]), Some(2));
        assert_eq!(change(&[1, 2, 3], &[1, 3]), Some(1));
        assert_eq!(change(&[1, 2, 3], &[1, 2]), Some(1));
        assert_eq!(change(&[1, 2, 3], &[4, 2, 5]), Some(2));
        assert_eq!(change(&[1, 2, 3], &[]), None);
        assert_eq!(change(&[], &[1]), Some(0));
    }
}
