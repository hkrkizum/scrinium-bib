//! Show a generated label while editing a registration draft.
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

#[cfg(test)]
mod tests {
    use super::*;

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
