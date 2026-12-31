//! Render the configured citation format while retaining selection order.
/// Preview a new label. IDs are issued only when the transaction commits.
pub(crate) fn preview(
    draft: &scrinium_model::form::Draft,
    template: &str,
) -> Option<(&'static str, String)> {
    if draft.key.is_empty() {
        let (_, work) = draft.parse().ok()?;
        return reference_application::naming::label_stem(template, &work)
            .map(|stem| ("key-suggestion", stem));
    }
    None
}

/// Explicit citation commands always use Quarto. The default plain key
/// mode keeps the original Quarto behavior for a multiple selection.
pub(crate) fn copy_text(format: &str, keys: &[String], citation: bool) -> Option<String> {
    let first = keys.first()?;
    if !citation && format == "key" && keys.len() == 1 {
        return Some(first.clone());
    }
    let mut seen = std::collections::HashSet::new();
    if keys.iter().any(|key| !seen.insert(key)) {
        return None;
    }
    Some(
        if citation || format == "quarto" || (format == "key" && keys.len() > 1) {
            reference_citation::quarto::citation(keys)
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
    fn registration_only_previews_generated_labels() {
        let mut draft = scrinium_model::form::Draft {
            title: "Sample".into(),
            year: "2024".into(),
            key: "fig-A".into(),
            ..Default::default()
        };
        assert_eq!(preview(&draft, "{year}"), None);
        draft.key.clear();
        assert_eq!(
            preview(&draft, "{year}"),
            Some(("key-suggestion", "2024".into()))
        );
        draft.key = "Alpha".into();
        assert_eq!(preview(&draft, "{year}"), None);
    }
}
