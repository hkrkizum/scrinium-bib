//! Keep the exact text of a query unless the user edits a condition.

use crate::worker::SearchField;
use reference_storage::advanced::{FlatQuery, inspect};

const DEFAULTS: [&str; 4] = ["title", "author", "journal", "year"];
// The search grammar permits 80 tokens, including the operators.
pub(super) const MAX_ROWS: usize = 40;

pub(super) fn catalog() -> impl Iterator<Item = &'static str> {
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

pub(super) fn expression(any: bool, mut terms: Vec<(String, String)>) -> String {
    terms.retain(|(_, value)| !value.trim().is_empty());
    FlatQuery { any, terms }.to_string()
}

pub(super) fn valid(text: &str) -> bool {
    inspect(text).is_ok()
}

pub(super) fn from_bar(field: SearchField, original: &str, display: &str) -> String {
    if field == SearchField::Advanced {
        crate::form::field_value(original, display)
    } else {
        display.to_owned()
    }
}

// Preserve explicit empty-field matches and compound groups in the text editor.
// An empty row in the visual form always means "omit this condition".
pub(super) fn initial(field: SearchField, text: &str) -> Option<FlatQuery> {
    let mut rows = if text.trim().is_empty() {
        FlatQuery::default()
    } else if field == SearchField::Advanced {
        let mut rows = inspect(text).ok()??;
        for (name, value) in &mut rows.terms {
            match name.as_str() {
                "container" => *name = "journal".into(),
                "type" => *name = "kind".into(),
                _ => {}
            }
            if value.trim().is_empty()
                || value.contains(['\n', '\r', '\t'])
                || !catalog().any(|key| key == name)
            {
                return None;
            }
        }
        rows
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
        FlatQuery {
            any: false,
            terms: vec![(name.into(), text.into())],
        }
    };
    for key in DEFAULTS {
        if rows.terms.len() < MAX_ROWS && !rows.terms.iter().any(|(name, _)| name == key) {
            rows.terms.push((key.into(), String::new()));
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
            rows.terms
                .iter()
                .map(|(k, _)| k.as_str())
                .collect::<Vec<_>>(),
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
            ("author".into(), r#"Van "A" \ (B) OR x:y"#.into()),
            ("author".into(), "Xu".into()),
            ("keyword".into(), "   ".into()),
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
        let shown = crate::form::single_line(raw);
        assert_eq!(shown, "title:Alpha OR year:1997");
        assert_eq!(from_bar(SearchField::Advanced, raw, &shown), raw);
        assert_eq!(from_bar(SearchField::Title, raw, &shown), shown);
        assert_eq!(from_bar(SearchField::Advanced, raw, "title:ab"), "title:ab");
        assert_eq!(from_bar(SearchField::Advanced, raw, ""), "");
        assert!(initial(SearchField::Advanced, "title:\"a\tb\"").is_none());
        assert!(initial(SearchField::Advanced, "title:a\tOR\ttitle:b").is_some());
    }

    #[test]
    fn raw_mode_keeps_compound_empty_and_invalid_input_intact() {
        for text in [
            "(title:PHQ OR title:HAM) AND year:2024",
            "any:test OR pdf:main AND tag:one",
            r#"doi:"""#,
            "year:bad",
            "author:",
            "custom:term",
        ] {
            assert!(initial(SearchField::Advanced, text).is_none(), "{text}");
        }
        assert!(valid("year:2022..2025 AND (mesh:Mice OR keyword:exercise)"));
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
