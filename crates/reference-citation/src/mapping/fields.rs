//! Access public work-level fields and build the container title.

use hayagriva::types::{EntryType as T, FormatString};
use reference_domain::Bibliography;

pub(crate) const MISSING_ABBREVIATION: &str = "Missing journal abbreviation";

/// A rendering session checks the actual bibliography branch for this advisory.
pub(crate) enum AbbreviationCheck {
    Immediate,
    DeferToStyle,
}

pub(super) struct Fields<'a>(pub(super) &'a Bibliography);

pub(super) fn nonempty(value: &str) -> Option<&str> {
    let text = value.trim();
    (!text.is_empty()).then_some(text)
}

impl<'a> Fields<'a> {
    pub(super) fn values(&self, key: &str) -> impl Iterator<Item = &'a str> {
        self.0
            .metadata
            .iter()
            .filter(move |f| f.author.is_none() && f.name == key)
            .filter_map(|f| nonempty(&f.value))
    }

    pub(super) fn first(&self, key: &str) -> Option<&'a str> {
        self.values(key).next()
    }

    pub(super) fn container(
        &self,
        kind: T,
        check: AbbreviationCheck,
        warn: &mut impl FnMut(&str),
    ) -> Option<FormatString> {
        let mut short = None;
        if kind == T::Periodical {
            let mut candidates = self.values("journal-abbreviation");
            short = candidates.next();
            match short {
                None if matches!(check, AbbreviationCheck::Immediate) => warn(MISSING_ABBREVIATION),
                Some(first) if candidates.any(|v| v != first) => {
                    warn("Ambiguous journal abbreviation")
                }
                _ => {}
            }
        }
        let fallback = match kind {
            T::Book => self.first("book-title"),
            T::Proceedings => self.first("proceedings-title"),
            T::Web | T::Thread | T::Blog => self.first("website-title"),
            T::Repository => self.first("repository"),
            _ => None,
        };
        let long = self
            .0
            .container_title
            .as_deref()
            .and_then(nonempty)
            .or(fallback);
        if long.is_none()
            && matches!(
                kind,
                T::Periodical | T::Book | T::Proceedings | T::Newspaper
            )
        {
            warn("Missing container");
        }
        long.or(short).map(|value| title(value, short))
    }
}

pub(super) fn title(long: &str, short: Option<&str>) -> FormatString {
    match short {
        Some(short) => FormatString::with_short(long, short),
        None => FormatString::with_value(long),
    }
}
