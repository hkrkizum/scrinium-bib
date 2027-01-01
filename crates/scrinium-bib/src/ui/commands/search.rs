//! One bilingual ranking for the command palette and shortcut editor.
use super::{ALL, Action, Keymap};
use crate::i18n;
use std::{cmp::Reverse, sync::LazyLock};
use unicode_normalization::UnicodeNormalization;

fn normalize(text: &str) -> String {
    text.nfkc().flat_map(char::to_lowercase).collect()
}

struct Command {
    action: Action,
    titles: [String; 2],
}

// Cache only immutable names. Shortcuts can change while the picker is open.
static COMMANDS: LazyLock<Vec<Command>> = LazyLock::new(|| {
    ALL.iter()
        .map(|&action| Command {
            action,
            titles: i18n::translations(action.text()).map(normalize),
        })
        .collect()
});

// Favor a whole word or a prefix, then contiguous text. For a subsequence,
// reward initials and penalize gaps in characters, not UTF-8 bytes.
fn score(text: &str, term: &str) -> Option<usize> {
    if text == term {
        return Some(100);
    }
    if text.starts_with(term) {
        return Some(90);
    }
    if text.contains(term) {
        return Some(80);
    }
    let mut remaining = term.chars().peekable();
    let mut boundary = true;
    let mut initials = 0;
    let mut gaps = 0;
    let mut started = false;
    for ch in text.chars() {
        if remaining.next_if_eq(&ch).is_some() {
            started = true;
            initials += usize::from(boundary);
            if remaining.peek().is_none() {
                return Some(40usize.saturating_sub(gaps) + initials.min(6) * 5);
            }
        } else if started {
            gaps += 1;
        }
        boundary = !ch.is_alphanumeric();
    }
    None
}

impl Command {
    fn rank(&self, query: &str, shortcut: &str) -> Option<(bool, usize, Reverse<usize>)> {
        let exact = shortcut == query || self.titles.iter().any(|title| title == query);
        let mut total = 0;
        let mut length = 0;
        for term in query.split_whitespace() {
            // Match each term within one field. Never stitch unrelated aliases
            // or letters from a shortcut onto the end of a command name.
            // Prefer the shorter matching label when scores tie.
            let captions = self.titles.iter().filter_map(|title| {
                score(title, term).map(|points| (points, Reverse(title.chars().count())))
            });
            // A visible substring outranks even an exact hidden alias.
            let aliases = self.action.aliases().split_whitespace().filter_map(|word| {
                score(word, term).map(|points| (points.saturating_sub(25), Reverse(word.len())))
            });
            let key = shortcut
                .contains(term)
                .then_some((80, Reverse(shortcut.len())));
            let (points, Reverse(size)) = captions.chain(aliases).chain(key).max()?;
            total += points;
            length += size;
        }
        Some((exact, total, Reverse(length)))
    }
}

pub(super) trait CommandSearch {
    fn filter(&self, query: &str) -> Vec<Action>;
}

impl CommandSearch for Keymap {
    fn filter(&self, query: &str) -> Vec<Action> {
        let normalized = normalize(query.trim());
        let query = normalized
            .strip_suffix("...")
            .filter(|prefix| !prefix.trim().is_empty())
            .unwrap_or(&normalized)
            .trim_end();
        if query.is_empty() {
            return ALL.to_vec();
        }
        let mut matches: Vec<_> = COMMANDS
            .iter()
            .filter_map(|command| {
                let shortcut = self.get(command.action).to_ascii_lowercase();
                command
                    .rank(query, &shortcut)
                    .map(|rank| (Reverse(rank), command.action))
            })
            .collect();
        // Equal scores stay in the same order as an empty palette.
        matches.sort_by_key(|&(rank, _)| rank);
        matches.into_iter().map(|(_, action)| action).collect()
    }
}
