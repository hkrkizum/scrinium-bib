//! Boundary reader for existing .bib files. No macro expansion, TeX
//! interpretation, attachment resolution or conversion of external records.

use crate::Result;
use crate::quarto::format::invalid_bibliography as invalid;

pub(super) fn read(source: &str, mut collect: impl FnMut(String) -> Result<()>) -> Result<()> {
    let mut input = Input(source);
    while !input.peek().is_empty() {
        input.require('@')?;
        let kind = input.name()?;
        let close = if input.take('{') {
            '}'
        } else {
            input.require('(')?;
            ')'
        };
        if kind.eq_ignore_ascii_case("comment") {
            input.delimited(close)?;
        } else if kind.eq_ignore_ascii_case("preamble") || kind.eq_ignore_ascii_case("string") {
            if kind.eq_ignore_ascii_case("string") {
                input.name()?;
                input.require('=')?;
            }
            input.value()?;
            input.take(',');
            input.require(close)?;
        } else {
            collect(input.word()?.to_owned())?;
            while !input.take(close) {
                input.require(',')?;
                if input.take(close) {
                    break;
                }
                // BibLaTeX aliases can collide with an otherwise unused key.
                if input.name()?.eq_ignore_ascii_case("ids") {
                    return Err(invalid());
                }
                input.require('=')?;
                input.value()?;
            }
        }
    }
    Ok(())
}

struct Input<'a>(&'a str);

impl<'a> Input<'a> {
    fn peek(&mut self) -> &'a str {
        loop {
            self.0 = self.0.trim_ascii_start();
            if !self.0.starts_with('%') {
                return self.0;
            }
            self.0 = self.0.split_once(['\r', '\n']).map_or("", |(_, rest)| rest);
        }
    }

    fn take(&mut self, ch: char) -> bool {
        if let Some(rest) = self.peek().strip_prefix(ch) {
            self.0 = rest;
            return true;
        }
        false
    }

    fn require(&mut self, ch: char) -> Result<()> {
        self.take(ch).then_some(()).ok_or_else(invalid)
    }

    fn word(&mut self) -> Result<&'a str> {
        let input = self.peek();
        let end = input
            .find(|ch: char| ch.is_whitespace() || "{}(),=\"@#%".contains(ch))
            .unwrap_or(input.len());
        if end == 0 {
            return Err(invalid());
        }
        self.0 = &input[end..];
        Ok(&input[..end])
    }

    fn name(&mut self) -> Result<&'a str> {
        let word = self.word()?;
        if !word.starts_with(|c: char| c.is_ascii_alphabetic())
            || !word
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_:.".contains(c))
        {
            return Err(invalid());
        }
        Ok(word)
    }

    fn value(&mut self) -> Result<()> {
        loop {
            if self.take('{') {
                self.delimited('}')?;
            } else if self.take('"') {
                self.delimited('"')?;
            } else {
                self.word()?;
            }
            if !self.take('#') {
                return Ok(());
            }
        }
    }

    fn delimited(&mut self, close: char) -> Result<()> {
        let mut depth = 0usize;
        let mut chars = self.0.chars();
        while let Some(ch) = chars.next() {
            match ch {
                '\\' => {
                    chars.next().ok_or_else(invalid)?;
                }
                c if c == close && depth == 0 => {
                    self.0 = chars.as_str();
                    return Ok(());
                }
                '{' => depth += 1,
                '}' => depth = depth.checked_sub(1).ok_or_else(invalid)?,
                _ => {}
            }
        }
        Err(invalid())
    }
}
