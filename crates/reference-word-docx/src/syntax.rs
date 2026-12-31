//! Delimiters, key lists and page locators shared by both manuscript formats.
use crate::model::{Error, Result};
use reference_citation::quarto::{annotate, unlabel, valid_key};
use reference_word::protocol::Options;
use serde::{Deserialize, Serialize};

const BAD: Error = Error::Unsupported;
/// Maximum project references in one native Word CITATION group.
pub const MAX_GROUP: usize = 20;
/// Maximum UTF-8 length of one bracketed citation, including delimiters.
pub const MAX_MARKER_BYTES: usize = 8192;

/// One marker in reading order, before project resolution.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Site {
    /// Literal marker, including the brackets, without surrounding prose.
    pub text: String,
    /// Bare project keys in the requested order, without display labels.
    pub keys: Vec<String>,
    /// Page range or labeled chapter/section, only for a single citation.
    pub page: Option<String>,
    /// Local prefix, suffix and author suppression, never the cited page.
    pub modifiers: Options,
}

/// One project-specific manuscript notation. No fallback or autodetection.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Syntax {
    /// Explicit Scrinium citations such as `[[cite:Key; Other]]`.
    #[default]
    Standard,
    /// Pandoc-style citations such as `[@Key; @Other]`.
    Pandoc,
    /// A plain key list between user-defined delimiters.
    Custom {
        /// Opening delimiter, e.g. "{{ref:".
        open: String,
        /// Closing delimiter, e.g. "}}".
        close: String,
    },
}

// Neither a key nor a page locator can contain these characters. Two
// consecutive angle brackets are safe too, unlike single '<' or '>'.
fn delimiter(value: &str) -> bool {
    const BRACKETS: &str = concat!(
        "[]{}()!*^|=",
        "\u{3008}\u{3009}\u{300a}\u{300b}\u{300c}\u{300d}\u{300e}\u{300f}",
        "\u{3010}\u{3011}\u{3014}\u{3015}\u{3016}\u{3017}\u{3018}\u{3019}\u{301a}\u{301b}",
        "\u{ff08}\u{ff09}\u{ff3b}\u{ff3d}\u{ff5b}\u{ff5d}\u{ab}\u{bb}\u{2039}\u{203a}"
    );
    value.len() <= 64
        && value.chars().count() <= 16
        && (value.starts_with("<<")
            || value.starts_with(">>")
            || value.starts_with(|c: char| BRACKETS.contains(c)))
        && value.chars().all(|c| {
            c.is_alphanumeric()
                || BRACKETS.contains(c)
                || c.is_ascii_punctuation() && !matches!(c, '@' | ',' | ';')
        })
}

impl Syntax {
    /// Check for bounded, distinct delimiters that cannot split a valid key.
    pub fn valid(&self) -> bool {
        match self {
            Self::Standard | Self::Pandoc => true,
            Self::Custom { open, close } => {
                delimiter(open)
                    && delimiter(close)
                    && open.chars().next() != close.chars().next()
                    && !open.contains(close)
                    && !close.contains(open)
            }
        }
    }

    pub(crate) fn delimiters(&self) -> (&str, &str) {
        match self {
            Self::Standard => ("[[cite:", "]]"),
            Self::Pandoc => ("[@", "]"),
            Self::Custom { open, close } => (open, close),
        }
    }

    /// Format ordered project keys and an optional locator like "pp. 2-4".
    /// Groups cannot carry a locator or repeat a key.
    pub fn format(&self, keys: &[String], locator: Option<&str>) -> Result<String> {
        self.format_keys(keys, None, locator)
    }

    /// Add a display hint to each public ID. Foreign keys stay literal.
    /// Labels match keys by position and are never used to identify a work.
    pub fn format_labeled(
        &self,
        keys: &[String],
        labels: &[String],
        locator: Option<&str>,
    ) -> Result<String> {
        self.format_keys(keys, Some(labels), locator)
    }

    fn format_keys(
        &self,
        keys: &[String],
        labels: Option<&[String]>,
        locator: Option<&str>,
    ) -> Result<String> {
        if !self.valid() || labels.is_some_and(|values| values.len() != keys.len()) {
            return Err(BAD);
        }
        check_keys(keys, locator.is_some())?;
        let (open, close) = self.delimiters();
        let mut text = String::from(open);
        for (index, key) in keys.iter().enumerate() {
            if index > 0 {
                text.push_str(if *self == Self::Pandoc { "; @" } else { "; " });
            }
            if let Some(values) = labels {
                let marked = annotate(key, &values[index]);
                // A bare Pandoc key ends at a double hyphen. Braces make
                // the complete annotated key a single citation token.
                if *self == Self::Pandoc && marked != *key {
                    text.push('{');
                    text.push_str(&marked);
                    text.push('}');
                } else {
                    text.push_str(&marked);
                }
            } else {
                text.push_str(key);
            }
            if text.len() > MAX_MARKER_BYTES {
                return Err(Error::TooLarge);
            }
        }
        if let Some(value) = locator {
            if !valid_locator(value) {
                return Err(BAD);
            }
            text.push_str(", ");
            text.push_str(value);
        }
        text.push_str(close);
        if text.len() > MAX_MARKER_BYTES {
            return Err(Error::TooLarge);
        }
        Ok(text)
    }

    pub(super) fn marker(&self, text: &str) -> Result<(Site, Vec<String>)> {
        let (open, close) = self.delimiters();
        let body = text
            .strip_prefix(open)
            .and_then(|s| s.strip_suffix(close))
            .ok_or(BAD)?;
        let mut parts = body.split('|');
        let body = parts.next().ok_or(BAD)?;
        let mut modifiers = Options::default();
        for option in parts {
            match option.trim() {
                "suppress-author" if !modifiers.suppress_author => modifiers.suppress_author = true,
                arg if arg.starts_with("prefix=") && modifiers.prefix.is_empty() => {
                    modifiers.prefix = format!("{} ", affix(&arg["prefix=".len()..])?)
                }
                arg if arg.starts_with("suffix=") && modifiers.suffix.is_empty() => {
                    modifiers.suffix = format!(" {}", affix(&arg["suffix=".len()..])?)
                }
                _ => return Err(BAD),
            }
        }
        modifiers.validate().map_err(|_| BAD)?;
        let mut keys = Vec::new();
        let mut pages = Vec::new();
        for item in body.split(';') {
            let item = if let Some((key, locator)) = item.split_once(',') {
                pages.push(page(locator)?);
                key
            } else {
                item
            };
            if keys.len() >= MAX_GROUP {
                return Err(BAD);
            }
            let key = match self {
                Self::Pandoc if keys.is_empty() => item.trim_end(),
                Self::Pandoc => item.trim().strip_prefix('@').ok_or(BAD)?,
                _ => item.trim(),
            };
            let id = match self {
                Self::Pandoc => match key.strip_prefix('{') {
                    Some(inner) => unlabel(inner.strip_suffix('}').ok_or(BAD)?).ok_or(BAD)?,
                    None => key,
                },
                _ => unlabel(key).ok_or(BAD)?,
            };
            keys.push(id.into());
        }
        check_keys(&keys, false)?;
        // Ambiguous trailing page numbers must not become group locators.
        // Require every member to have its own explicit locator, or none.
        if (!pages.is_empty() && pages.len() != keys.len())
            || (modifiers.suppress_author && keys.len() != 1)
        {
            return Err(BAD);
        }
        let page = if keys.len() == 1 { pages.pop() } else { None };
        Ok((
            Site {
                text: text.into(),
                keys,
                page,
                modifiers,
            },
            pages,
        ))
    }
}

fn affix(value: &str) -> Result<&str> {
    let text = value.trim();
    if text.is_empty() || text.contains([';', '@', '[', ']']) {
        return Err(BAD);
    }
    Ok(text)
}

fn check_keys(keys: &[String], has_page: bool) -> Result<()> {
    if keys.is_empty() || keys.len() > MAX_GROUP || (keys.len() > 1 && has_page) {
        return Err(BAD);
    }
    for (index, key) in keys.iter().enumerate() {
        if key.len() > MAX_MARKER_BYTES || !valid_key(key) || keys[..index].contains(key) {
            return Err(BAD);
        }
    }
    Ok(())
}

/// Whether a page, chapter or section locator can be copied into a single citation.
pub fn valid_locator(value: &str) -> bool {
    value.len() <= MAX_MARKER_BYTES && !value.chars().any(char::is_control) && page(value).is_ok()
}

fn page(value: &str) -> Result<String> {
    let number = |s: &str| {
        let s = s.trim();
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(BAD);
        }
        s.parse::<u32>().ok().filter(|&n| n != 0).ok_or(BAD)
    };
    let locator = value.trim();
    for label in ["chap. ", "sec. "] {
        if let Some(n) = locator.strip_prefix(label) {
            let n = n.trim();
            if n.len() > 64
                || n.split('.')
                    .any(|part| part.trim() != part || number(part).is_err())
            {
                return Err(BAD);
            }
            return Ok(format!("{label}{n}"));
        }
    }
    if let Some(n) = locator.strip_prefix("p.") {
        return Ok(number(n)?.to_string());
    }
    let (first, last) = locator
        .strip_prefix("pp.")
        .and_then(|s| s.split_once(['-', '\u{2013}']))
        .ok_or(BAD)?;
    let (first, last) = (number(first)?, number(last)?);
    if last < first {
        return Err(BAD);
    }
    Ok(format!("{first}-{last}"))
}
