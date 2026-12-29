//! Strict codec for the supported subset of Word CITATION instructions.
use crate::{Blocked, protocol::Options};
use std::collections::HashSet;

const BAD: Blocked = Blocked::UnsupportedFields;

/// A field with one set of modifiers shared by every tag at this occurrence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Citation {
    /// Tags in presentation order.
    pub tags: Vec<String>,
    /// This occurrence's display settings.
    pub options: Options,
    locale: Option<u32>,
    merge: bool,
}

fn token<'a>(rest: &mut &'a str) -> Result<&'a str, Blocked> {
    let input = rest.trim_start();
    let (word, tail) = if let Some(value) = input.strip_prefix('"') {
        let (word, tail) = value.split_once('"').ok_or(BAD)?;
        if !tail.is_empty() && !tail.starts_with(char::is_whitespace) {
            return Err(BAD);
        }
        (word, tail)
    } else {
        let (word, tail) = input.split_at(input.find(char::is_whitespace).unwrap_or(input.len()));
        if word.contains('"') {
            return Err(BAD);
        }
        (word, tail)
    };
    if word.is_empty() {
        return Err(BAD);
    }
    *rest = tail;
    Ok(word)
}

fn tag(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl Citation {
    /// Check tag uniqueness and reject instructions in modifier values.
    pub fn new(tags: Vec<String>, options: Options) -> Result<Self, Blocked> {
        let mut seen = HashSet::new();
        if !(1..=20).contains(&tags.len())
            || tags
                .iter()
                .any(|t| !tag(t) || !seen.insert(t.to_ascii_lowercase()))
        {
            return Err(BAD);
        }
        options.validate().map_err(|_| BAD)?;
        Ok(Self {
            tags,
            options,
            locale: None,
            merge: false,
        })
    }

    /// Reject ambiguous, duplicate or unknown switches. Never evaluate field text.
    pub fn parse(code: &str) -> Result<Self, Blocked> {
        if code.len() > 8192 {
            return Err(BAD);
        }
        let mut rest = code;
        if !token(&mut rest)?.eq_ignore_ascii_case("CITATION") {
            return Err(BAD);
        }
        let mut tags = vec![];
        let mut options = Options::default();
        let mut locale = None;
        let mut merge = false;
        let mut seen = HashSet::new();
        let mut add = |arg: &str| -> Result<(), Blocked> {
            if !tag(arg) || tags.len() >= 20 {
                return Err(BAD);
            }
            tags.push(arg.to_string());
            Ok(())
        };
        add(token(&mut rest)?)?;
        while !rest.trim().is_empty() {
            if !rest.trim_start().starts_with('\\') {
                return Err(BAD);
            }
            let switch = token(&mut rest)?.to_ascii_lowercase();
            if switch != r"\m" && !seen.insert(switch.clone()) {
                return Err(BAD);
            }
            match switch.as_str() {
                r"\m" => add(token(&mut rest)?)?,
                r"\p" => options.page = token(&mut rest)?.into(),
                r"\f" => options.prefix = token(&mut rest)?.into(),
                r"\s" => options.suffix = token(&mut rest)?.into(),
                r"\n" => options.suppress_author = true,
                r"\y" => options.suppress_year = true,
                r"\t" => options.suppress_title = true,
                r"\l" => locale = Some(token(&mut rest)?.parse::<u32>().map_err(|_| BAD)?),
                r"\*" if token(&mut rest)?.eq_ignore_ascii_case("MERGEFORMAT") => merge = true,
                _ => return Err(BAD),
            }
        }
        Ok(Self {
            locale,
            merge,
            ..Self::new(tags, options)?
        })
    }

    fn arguments(&self) -> String {
        let mut items = vec![self.tags.join(r" \m ")];
        if let Some(id) = self.locale {
            items.push(format!(r"\l {id}"));
        }
        for (key, value) in [
            ("p", &self.options.page),
            ("f", &self.options.prefix),
            ("s", &self.options.suffix),
        ] {
            if !value.is_empty() {
                items.push(format!("\\{key} \"{value}\""));
            }
        }
        for (flag, key) in [
            (self.options.suppress_author, r"\n"),
            (self.options.suppress_year, r"\y"),
            (self.options.suppress_title, r"\t"),
            (self.merge, r"\* MERGEFORMAT"),
        ] {
            if flag {
                items.push(key.into());
            }
        }
        items.join(" ")
    }

    /// Canonical Word field code.
    pub fn code(&self) -> String {
        format!(" CITATION {} ", self.arguments())
    }
}
