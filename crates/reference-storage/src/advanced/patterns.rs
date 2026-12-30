//! Regex predicates use the original stored text, before search normalization.

use regex::{Regex, RegexBuilder};
use rusqlite::{Transaction, functions::FunctionFlags};

use crate::{Result, StorageError};

pub(super) const INVALID: StorageError = StorageError::InvalidField("query");

#[derive(Default)]
pub(super) struct Patterns(Vec<Regex>);

impl Patterns {
    pub(super) fn slot(&mut self, pattern: &str) -> Result<usize> {
        if let Some(i) = self.0.iter().position(|re| re.as_str() == pattern) {
            return Ok(i);
        }
        // A short counted repetition can otherwise expand into a huge NFA.
        let regex = RegexBuilder::new(pattern)
            .nest_limit(64)
            .size_limit(1024 * 1024)
            .dfa_size_limit(256 * 1024)
            .build()
            .map_err(|_| INVALID)?;
        let slot = self.0.len();
        self.0.push(regex);
        Ok(slot)
    }

    pub(super) fn register(self, tx: &Transaction<'_>) -> Result<()> {
        if self.0.is_empty() {
            return Ok(());
        }
        // One request owns the connection until its count and page are read.
        // Replace the previous set instead of accumulating a per-library cache.
        let flags = FunctionFlags::SQLITE_UTF8
            | FunctionFlags::SQLITE_DETERMINISTIC
            | FunctionFlags::SQLITE_DIRECTONLY;
        tx.create_scalar_function("query_regex", 2, flags, move |ctx| {
            let slot = usize::from(ctx.get::<u16>(0)?);
            let text = ctx.get_raw(1).as_str_or_null()?;
            Ok(self
                .0
                .get(slot)
                .zip(text)
                .is_some_and(|(re, value)| re.is_match(value)))
        })?;
        Ok(())
    }
}
