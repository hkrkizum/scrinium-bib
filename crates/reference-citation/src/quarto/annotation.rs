//! Optional human-readable hints never participate in resolving a work.
use reference_domain::citation_token;

/// Embedded source for the optional Quarto project filter.
pub const FILTER_LUA: &str = include_str!("scrinium.lua");

/// Consistent spelling for manuscript copies, even for multi-word names.
/// No untrusted delimiter, line break or Markdown directive enters the marker.
pub fn annotate(id: &str, label: &str) -> String {
    if citation_token(id).is_none() {
        return id.to_owned();
    }
    let mut value = String::new();
    let mut separate = false;
    for c in label.chars() {
        if !c.is_alphanumeric() && c != '_' {
            separate = !value.is_empty();
            continue;
        }
        if value.len() + usize::from(separate) + c.len_utf8() > 96 {
            break;
        }
        if separate {
            value.push('-');
            separate = false;
        }
        value.push(c);
    }
    if value.is_empty() {
        id.to_owned()
    } else {
        format!("{id}--{value}")
    }
}

/// Interpret the first delimiter only on a full, canonical public ID.
/// Unrelated author-owned keys keep their spelling.
pub fn unlabel(key: &str) -> Option<&str> {
    let Some((id, label)) = key.split_once("--") else {
        return Some(key);
    };
    if citation_token(id).is_none() {
        return Some(key);
    }
    (!label.is_empty()
        && !label
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "[]{}|,;@".contains(c)))
    .then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn labels_are_decoration_not_identifiers() {
        let id = "rsehp42w6ebgxhjaw7z3sc5xfbm";
        assert_eq!(
            annotate(id, "  \u{5c71}\u{7530} ]], |2026"),
            format!("{id}--\u{5c71}\u{7530}-2026")
        );
        assert_eq!(annotate(id, ""), id);
        assert_eq!(unlabel(&format!("{id}--Yamada-2026")), Some(id));
        assert_eq!(unlabel(&format!("{id}--")), None);
        assert_eq!(unlabel("abc--test"), Some("abc--test"));
        assert_eq!(annotate("old", "label"), "old");
        assert_eq!(unlabel(&format!("{id}--illegal|text")), None);
    }
}
