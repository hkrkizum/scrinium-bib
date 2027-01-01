//! Keep the exact text of a query unless the user edits a condition.

use crate::services::worker::SearchField;
use reference_storage::advanced::{Condition, FlatQuery, inspect};

use std::{
    io::{self, Write},
    path::Path,
};
pub(crate) fn write_query(path: &Path, query: &str) -> io::Result<()> {
    // Publish only the complete file. A concurrent creator must win the race.
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(query.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|err| err.error)?;
    Ok(())
}

const DEFAULTS: [&str; 4] = ["title", "author", "journal", "year"];
// The search grammar permits 80 tokens, including the operators.
pub(crate) const MAX_ROWS: usize = 40;

pub(crate) fn catalog() -> impl Iterator<Item = &'static str> {
    DEFAULTS
        .into_iter()
        .chain([
            "any",
            "abstract",
            "tag",
            "collection",
            "kind",
            "key",
            "doi",
            "pmid",
            "pdf",
        ])
        .chain(reference_domain::metadata_keys())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Operator {
    #[default]
    Literal,
    Exclude,
    Regex,
    ExcludeRegex,
    Empty,
    Present,
}

impl Operator {
    pub(crate) const ALL: [Self; 6] = [
        Self::Literal,
        Self::Exclude,
        Self::Regex,
        Self::ExcludeRegex,
        Self::Empty,
        Self::Present,
    ];

    pub(crate) fn takes_value(self) -> bool {
        !matches!(self, Self::Empty | Self::Present)
    }

    pub(crate) fn regex(self) -> bool {
        matches!(self, Self::Regex | Self::ExcludeRegex)
    }

    pub(crate) fn supports(self, field: &str) -> bool {
        match field {
            "any" => self.takes_value(),
            "pdf" => !self.regex(),
            _ => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Term {
    pub(crate) field: &'static str,
    pub(crate) operator: Operator,
    pub(crate) value: String,
}

impl Term {
    pub(crate) fn literal(field: &'static str, value: &str) -> Self {
        Self {
            field,
            operator: Operator::Literal,
            value: value.into(),
        }
    }

    fn parsed(term: Condition) -> Option<Self> {
        let name = match term.field.as_str() {
            "container" => "journal",
            "type" => "kind",
            name => name,
        };
        let field = catalog().find(|&key| key == name)?;
        let value = term.value;
        if value.contains(['\n', '\r', '\t'])
            || (!term.regex && !value.is_empty() && value.trim().is_empty())
        {
            return None;
        }
        let operator = match (term.regex, value.is_empty(), term.negated) {
            (true, _, false) => Operator::Regex,
            (true, _, true) => Operator::ExcludeRegex,
            (false, true, false) => Operator::Empty,
            (false, true, true) => Operator::Present,
            (false, false, false) => Operator::Literal,
            (false, false, true) => Operator::Exclude,
        };
        Some(Self {
            field,
            operator,
            value,
        })
    }

    fn condition(mut self) -> Option<Condition> {
        let regex = self.operator.regex();
        // A hidden input is retained for switching back, never for submission.
        if !self.operator.takes_value() {
            self.value.clear();
        } else if self.value.is_empty() || (!regex && self.value.trim().is_empty()) {
            return None;
        }
        Some(Condition {
            field: self.field.into(),
            value: self.value,
            regex,
            negated: matches!(
                self.operator,
                Operator::Exclude | Operator::ExcludeRegex | Operator::Present
            ),
        })
    }
}

#[derive(Default)]
pub(crate) struct Form {
    pub(crate) any: bool,
    pub(crate) terms: Vec<Term>,
}

pub(crate) fn expression(any: bool, rows: impl IntoIterator<Item = Term>) -> String {
    let terms = rows.into_iter().filter_map(Term::condition).collect();
    FlatQuery { any, terms }.to_string()
}

pub(crate) fn valid(text: &str) -> bool {
    inspect(text).is_ok()
}

pub(crate) fn from_bar(field: SearchField, original: &str, display: &str) -> String {
    if field == SearchField::Advanced {
        reference_domain::field::field_value(original, display)
    } else {
        display.to_owned()
    }
}

// Inspect once for both validity and editability. A group or a value unsuited
// to a single-line input remains valid in the raw editor.
pub(crate) fn parse(text: &str) -> Result<Option<Form>, reference_storage::StorageError> {
    Ok(inspect(text)?.and_then(|query| {
        let terms = query
            .terms
            .into_iter()
            .map(Term::parsed)
            .collect::<Option<_>>()?;
        Some(Form {
            any: query.any,
            terms,
        })
    }))
}

pub(crate) fn initial(field: SearchField, text: &str) -> Option<Form> {
    let mut rows = if text.trim().is_empty() {
        Form::default()
    } else if field == SearchField::Advanced {
        parse(text).ok()??
    } else {
        let name = match field {
            SearchField::Title => "title",
            SearchField::Author => "author",
            SearchField::Container => "journal",
            SearchField::Year => "year",
            SearchField::Doi => "doi",
            SearchField::Pmid => "pmid",
            SearchField::Abstract => "abstract",
            SearchField::Tag => "tag",
            SearchField::CitationKey => "key",
            SearchField::Advanced => return None,
        };
        Form {
            any: false,
            terms: vec![Term::literal(name, text)],
        }
    };
    for key in DEFAULTS {
        if rows.terms.len() < MAX_ROWS && !rows.terms.iter().any(|term| term.field == key) {
            rows.terms.push(Term::literal(key, ""));
        }
    }
    Some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn default_rows_are_ready_with_or_without_a_quick_search() -> Result<(), &'static str> {
        let rows = initial(SearchField::Title, "").ok_or("missing rows")?;
        assert_eq!(
            rows.terms.iter().map(|term| term.field).collect::<Vec<_>>(),
            ["title", "author", "journal", "year"]
        );
        assert_eq!(expression(rows.any, rows.terms), "");
        let rows = initial(SearchField::Pmid, "00123").ok_or("missing rows")?;
        assert_eq!(expression(rows.any, rows.terms), r#"pmid:"00123""#);
        Ok(())
    }

    #[test]
    fn literals_never_add_conditions_and_repeated_fields_survive_reopening()
    -> Result<(), &'static str> {
        let values = vec![
            Term::literal("author", r#"Van "A" \ (B) OR x:y"#),
            Term::literal("author", "Xu"),
            Term::literal("keyword", "   "),
        ];
        let query = expression(true, values.clone());
        let rows = initial(SearchField::Advanced, &query).ok_or("missing rows")?;
        assert!(rows.any);
        assert_eq!(&rows.terms[..2], &values[..2]);
        assert_eq!(expression(rows.any, rows.terms), query);
        Ok(())
    }

    #[test]
    fn multiline_expressions_round_trip_through_the_quick_search_bar() {
        let raw = "title:Alpha\nOR\nyear:1997";
        let shown = reference_domain::field::single_line(raw);
        assert_eq!(shown, "title:Alpha OR year:1997");
        assert_eq!(from_bar(SearchField::Advanced, raw, &shown), raw);
        assert_eq!(from_bar(SearchField::Title, raw, &shown), shown);
        assert_eq!(from_bar(SearchField::Advanced, raw, "title:ab"), "title:ab");
        assert_eq!(from_bar(SearchField::Advanced, raw, ""), "");
        assert!(initial(SearchField::Advanced, "title:\"a\tb\"").is_none());
        assert!(initial(SearchField::Advanced, "title:a\tOR\ttitle:b").is_some());
    }

    #[test]
    fn pasted_operators_reopen_and_serialize_without_extra_conditions() -> Result<(), &'static str>
    {
        for text in [
            r#"doi:"" OR NOT pmid:"""#,
            r#"NOT author:"Doe" AND title:/(?i)A\/B\d+/ AND NOT tag:/^test$/"#,
            r#"title:/ / OR title:"/literal/""#,
        ] {
            let rows = initial(SearchField::Advanced, text).ok_or("missing rows")?;
            assert_eq!(expression(rows.any, rows.terms), text);
        }
        Ok(())
    }

    #[test]
    fn unused_inputs_and_hidden_values_do_not_change_explicit_empty_tests() {
        use super::Operator::*;
        let terms = [
            ("title", Literal, "  "),
            ("author", Exclude, ""),
            ("key", Regex, ""),
            ("year", ExcludeRegex, ""),
            ("doi", Empty, "ignored"),
            ("pmid", Present, "also ignored"),
            ("tag", Regex, " "),
            ("abstract", ExcludeRegex, r"(?i)^a/b\s+"),
        ]
        .map(|(field, operator, value)| Term {
            field,
            operator,
            value: value.into(),
        });
        assert_eq!(
            expression(false, terms),
            r#"doi:"" AND NOT pmid:"" AND tag:/ / AND NOT abstract:/(?i)^a\/b\s+/"#
        );
    }

    #[test]
    fn only_compatible_fields_and_operators_can_be_combined() {
        use super::Operator::*;
        for op in [Empty, Present] {
            assert!(!op.supports("any"));
            assert!(op.supports("pdf"));
        }
        for op in [Regex, ExcludeRegex] {
            assert!(!op.supports("pdf"));
            assert!(op.supports("any"));
        }
        for op in Operator::ALL {
            assert!(op.supports("year"));
        }
    }

    #[test]
    fn raw_mode_keeps_compound_and_invalid_input_intact() {
        for text in [
            "(title:PHQ OR title:HAM) AND year:2024",
            "any:test OR pdf:main AND tag:one",
            r#"NOT (doi:"" OR tag:/^a/) AND year:2024"#,
            "title:/[/",
            "year:bad",
            "author:",
            "custom:term",
        ] {
            assert!(initial(SearchField::Advanced, text).is_none(), "{text}");
        }
        assert!(valid("year:2022..2025 AND (mesh:Mice OR keyword:exercise)"));
        assert!(valid(r#"NOT (doi:"" OR tag:/^a/) AND year:2024"#));
        assert!(!valid("title:/[/"));
        assert!(!valid("year:2025..2020"));
        assert!(!valid("pdf:wrong"));
        assert!(!valid("year:2024 OR"));
        assert!(!valid(" "));
    }

    #[test]
    fn catalog_includes_core_imported_and_identifier_fields_without_aliases()
    -> Result<(), &'static str> {
        let keys = catalog().collect::<Vec<_>>();
        assert_eq!(keys.len(), keys.iter().collect::<HashSet<_>>().len());
        for key in [
            "pdf",
            "key",
            "mesh",
            "orcid",
            "affiliation",
            "keyword",
            "doi",
            "kind",
            "notes",
            "pmcid",
        ] {
            assert!(keys.contains(&key), "{key}");
        }
        let rows =
            initial(SearchField::Advanced, "container:Cell OR type:book").ok_or("missing rows")?;
        assert_eq!(
            expression(rows.any, rows.terms),
            r#"journal:"Cell" OR kind:"book""#
        );
        Ok(())
    }
}
