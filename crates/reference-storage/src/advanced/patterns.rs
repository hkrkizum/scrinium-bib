//! Regex predicates use the original stored text, before search normalization.

use regex::{Regex, RegexBuilder};
use rusqlite::{Transaction, functions::FunctionFlags};

use super::{Builder, INVALID, Result};

#[derive(Default)]
pub(super) struct Patterns(Vec<Regex>);

impl Patterns {
    fn slot(&mut self, pattern: &str) -> Result<usize> {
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

impl Builder {
    pub(super) fn regex_condition(&mut self, field: &str, value: &str) -> Result<String> {
        if field == "pdf" {
            // Attachment status is an enumerated filter, not a text field.
            return Err(INVALID);
        }
        let slot = self.patterns.slot(value)?;
        let test = |column: &str| format!("query_regex({slot},{column})");
        let author = test("coalesce(organization, trim(family || ' ' || given_name))");
        let labels = format!(
            "SELECT wl.work_id FROM work_labels wl JOIN labels l ON wl.label_id=l.id WHERE {}",
            test("l.name")
        );
        // Test each author, label and metadata value separately so anchors
        // apply to a single value and a match cannot cross record boundaries.
        Ok(match field {
            "title" => test("w.title"),
            "author" => format!("w.id IN (SELECT work_id FROM authors WHERE {author})"),
            "journal" | "container" => test("w.container_title"),
            "doi" => test("w.doi"),
            "kind" | "type" => test("w.kind"),
            "key" => test("w.citation_key"),
            "year" => test("CAST(w.year AS TEXT)"),
            "abstract" | "pmid" => {
                let column = if field == "abstract" {
                    "abstract_text"
                } else {
                    "pmid"
                };
                format!(
                    "w.id IN (SELECT work_id FROM work_details WHERE {})",
                    test(column)
                )
            }
            "tag" | "collection" => format!("w.id IN ({labels} AND l.kind='{field}')"),
            "any" => format!(
                "{} OR {} OR {} OR {} OR w.id IN (
                   SELECT work_id FROM authors WHERE {author}
                   UNION ALL SELECT work_id FROM work_details WHERE {} OR {}
                   UNION ALL SELECT work_id FROM work_metadata WHERE {} OR {}
                   UNION ALL {labels})",
                test("w.title"),
                test("w.citation_key"),
                test("w.container_title"),
                test("w.doi"),
                test("abstract_text"),
                test("pmid"),
                test("name"),
                test("value")
            ),
            _ => format!(
                "w.id IN (SELECT work_id FROM work_metadata WHERE name={} AND {})",
                self.bind(field.to_owned()),
                test("value")
            ),
        })
    }
}
