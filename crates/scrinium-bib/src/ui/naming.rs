//! Render the configured citation format while retaining selection order.
/// Preview the proposed unreserved stem or an output alias before saving.
pub(crate) fn preview(
    draft: &scrinium_model::form::Draft,
    template: &str,
) -> Option<(&'static str, String)> {
    if draft.key.is_empty() {
        let (_, work) = draft.parse().ok()?;
        return reference_application::naming::key_stem(template, &work)
            .map(|stem| ("key-suggestion", stem));
    }
    let original = reference_domain::CitationKey::new(&draft.key)?;
    let output = reference_citation::quarto::citation_key(original.as_str());
    (output != original.as_str()).then(|| ("quarto-alias", output.into_owned()))
}

/// Explicit citation commands always use Quarto. The default plain key
/// mode keeps the original Quarto behavior for a multiple selection.
pub(crate) fn copy_text(format: &str, keys: &[String], citation: bool) -> Option<String> {
    let first = keys.first()?;
    if !citation && format == "key" && keys.len() == 1 {
        return Some(first.clone());
    }
    let keys: Vec<_> = keys
        .iter()
        .map(|k| reference_citation::quarto::citation_key(k).into_owned())
        .collect();
    let mut seen = std::collections::HashSet::new();
    if keys.iter().any(|key| !seen.insert(key)) {
        return None;
    }
    Some(
        if citation || format == "quarto" || (format == "key" && keys.len() > 1) {
            reference_citation::quarto::citation(&keys)
        } else if format == "at" {
            format!("@{}", keys.join("\n@"))
        } else {
            first.clone()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_honors_the_library_format_and_explicit_citation_shortcuts() {
        let keys = vec!["c".into(), "a".into()];
        assert_eq!(copy_text("key", &keys[..1], false).as_deref(), Some("c"));
        assert_eq!(copy_text("at", &keys[..1], false).as_deref(), Some("@c"));
        assert_eq!(
            copy_text("quarto", &keys[..1], false).as_deref(),
            Some("[@c]")
        );
        assert_eq!(copy_text("key", &keys, false).as_deref(), Some("[@c; @a]"));
        assert_eq!(copy_text("at", &keys, false).as_deref(), Some("@c\n@a"));
        assert_eq!(copy_text("at", &keys, true).as_deref(), Some("[@c; @a]"));
        assert_eq!(copy_text("quarto", &[], true), None);
    }

    #[test]
    fn only_citation_formats_alias_legacy_keys() {
        let keys = vec!["\u{5c71}\u{7530}2024".into(), "Jones2025".into()];
        assert_eq!(
            copy_text("key", &keys[..1], false).as_deref(),
            Some(keys[0].as_str())
        );
        assert_eq!(
            copy_text("at", &keys, false).as_deref(),
            Some("@q266d8055c0b1dd795\n@Jones2025")
        );
        assert_eq!(
            copy_text("key", &keys, true).as_deref(),
            Some("[@q266d8055c0b1dd795; @Jones2025]")
        );
    }

    #[test]
    fn invalid_ascii_is_preserved_in_plain_copy_and_disambiguated_for_manuscripts() {
        let original = "A,B".to_owned();
        let alias = reference_citation::quarto::citation_key(&original).into_owned();
        let keys = std::slice::from_ref(&original);
        assert_eq!(copy_text("key", keys, false).as_ref(), Some(&original));
        assert!(reference_citation::quarto::valid_key(&alias));
        assert_eq!(copy_text("key", keys, true), Some(format!("[@{alias}]")));
        assert_eq!(copy_text("at", keys, false), Some(format!("@{alias}")));
        assert_eq!(copy_text("quarto", &[original, alias], false), None);
    }

    #[test]
    fn registration_preview_marks_an_alias_or_an_unreserved_stem() {
        let mut draft = scrinium_model::form::Draft {
            title: "Sample".into(),
            year: "2024".into(),
            key: "fig-A".into(),
            ..Default::default()
        };
        let alias = reference_citation::quarto::citation_key(&draft.key);
        assert_eq!(
            preview(&draft, "{year}"),
            Some(("quarto-alias", alias.into_owned()))
        );
        draft.key.clear();
        assert_eq!(
            preview(&draft, "{year}"),
            Some(("key-suggestion", "2024".into()))
        );
        draft.key = "Alpha".into();
        assert_eq!(preview(&draft, "{year}"), None);
    }
}
