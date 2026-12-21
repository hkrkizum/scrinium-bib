//! Render the configured citation format while retaining selection order.
/// Explicit citation commands always use Quarto. The default plain key
/// mode keeps the original Quarto behavior for a multiple selection.
pub(crate) fn copy_text(format: &str, keys: &[String], citation: bool) -> Option<String> {
    let first = keys.first()?;
    Some(
        if citation || format == "quarto" || (format == "key" && keys.len() > 1) {
            crate::table::citation(keys)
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
}
