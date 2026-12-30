//! Iterative token reader. Nested braces do not consume the call stack.
use crate::record::ParseError::{self, Malformed};
use std::collections::HashMap;

pub(super) struct Reader<'a> {
    pub rest: &'a str,
    pub strings: HashMap<String, String>,
    budget: usize,
}

impl<'a> Reader<'a> {
    pub fn new(text: &'a str) -> Self {
        // Bound total macro expansion, including nested @string definitions.
        Self {
            rest: text,
            strings: HashMap::new(),
            budget: text.len().saturating_mul(8).saturating_add(65536),
        }
    }

    pub fn skip(&mut self) {
        loop {
            self.rest = self.rest.trim_start();
            if !self.rest.starts_with('%') {
                return;
            }
            self.rest = self.rest.split_once('\n').map_or("", |(_, tail)| tail);
        }
    }

    pub fn take(&mut self, ch: char) -> bool {
        self.skip();
        if let Some(tail) = self.rest.strip_prefix(ch) {
            self.rest = tail;
            true
        } else {
            false
        }
    }

    pub fn require(&mut self, ch: char) -> Result<(), ParseError> {
        self.take(ch).then_some(()).ok_or(Malformed)
    }

    pub fn word(&mut self) -> Result<&'a str, ParseError> {
        self.skip();
        let end = self
            .rest
            .find(|c: char| c.is_whitespace() || "{}(),=\"@#%".contains(c))
            .unwrap_or(self.rest.len());
        if end == 0 {
            return Err(Malformed);
        }
        let (head, tail) = self.rest.split_at(end);
        self.rest = tail;
        Ok(head)
    }

    pub fn delimited(&mut self, close: char) -> Result<&'a str, ParseError> {
        let mut depth = 0usize;
        let mut escaped = false;
        for (index, ch) in self.rest.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            if ch == close && depth == 0 {
                let (value, tail) = self.rest.split_at(index);
                self.rest = &tail[ch.len_utf8()..];
                return Ok(value);
            }
            match ch {
                '\\' => escaped = true,
                '{' => depth += 1,
                '}' => depth = depth.checked_sub(1).ok_or(Malformed)?,
                _ => {}
            }
        }
        Err(Malformed)
    }

    pub fn value(
        &mut self,
        mut bindings: Option<&mut Vec<(String, String)>>,
    ) -> Result<String, ParseError> {
        self.require('=')?;
        let mut value = String::new();
        loop {
            if self.take('{') {
                value.push_str(self.delimited('}')?);
            } else if self.take('"') {
                value.push_str(self.delimited('"')?);
            } else {
                let key = self.word()?;
                let definition = self.strings.get(&key.to_ascii_lowercase());
                let expanded = definition.map_or(key, String::as_str);
                self.budget = self.budget.checked_sub(expanded.len()).ok_or(Malformed)?;
                if let (Some(bindings), Some(text)) = (&mut bindings, definition) {
                    bindings.push((key.to_owned(), text.clone()));
                }
                value.push_str(expanded);
            }
            if !self.take('#') {
                return Ok(value);
            }
        }
    }
}
