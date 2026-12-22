//! Japanese labels used by the output style manager.
use std::{collections::HashMap, sync::LazyLock};

fn lookup(key: &str) -> Option<&'static str> {
    static TEXT: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
        include_str!("view/ja.tsv")
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .collect()
    });
    TEXT.get(key).copied()
}

/// Resolve a style control or a shared library caption.
pub(crate) fn label(key: &'static str) -> &'static str {
    lookup(key).unwrap_or_else(|| crate::label(key))
}

/// Retain diagnostic details supplied by the formatter.
pub(super) fn warning(text: &str) -> String {
    if let Some(kind) = text.strip_prefix("Approximate type: ") {
        return format!("{} {}", label("style-approximate"), kind);
    }
    for key in ["Multiple values", "Omitted fields"] {
        if let Some(fields) = text.strip_prefix(key).and_then(|s| s.strip_prefix(": ")) {
            return format!("{} {}", label(key), fields);
        }
    }
    lookup(text).unwrap_or(text).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_preserve_new_messages_and_approximate_type_targets() {
        assert_eq!(warning("Future message"), "Future message");
        assert_ne!(warning("Missing year"), "Missing year");
        assert!(warning("Approximate type: webpage").contains("webpage"));
    }

    #[test]
    fn locale_and_title_diagnostics_include_japanese_guidance() {
        let locale = "Locale data incomplete; fallback terms may apply";
        assert_ne!(warning(locale), locale);
        assert!(warning("Check conflicting title punctuation").contains("\u{7565}\u{8a9e}"));
    }

    #[test]
    fn every_label_has_a_distinct_key_and_a_nonempty_translation() {
        let mut keys = std::collections::HashSet::new();
        for line in include_str!("view/ja.tsv").lines() {
            let Some((key, text)) = line.split_once('\t') else {
                assert!(line.is_empty());
                continue;
            };
            assert!(keys.insert(key));
            assert!(!text.trim().is_empty());
            assert_eq!(label(key), text);
        }
        for key in [
            "style-manager",
            "style-copy-citation",
            "style-copy-bibliography",
            "style-static",
            "style-format-loss",
        ] {
            assert!(keys.contains(key));
        }
    }
}
