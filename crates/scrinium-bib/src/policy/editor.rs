//! Standard fields, per-type visibility and saved field order.
use reference_domain::ReferenceKind;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SavedEditor {
    pub(crate) collapsed: bool,
    pub(crate) show_empty: bool,
    pub(crate) fields: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Choice {
    pub(crate) key: &'static str,
    pub(crate) enabled: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Layout {
    pub(crate) collapsed: bool,
    pub(crate) show_empty: bool,
    pub(crate) fields: Vec<Choice>,
}

impl Layout {
    pub(crate) fn new(kind: ReferenceKind) -> Self {
        let mut keys = kind.recommended_fields().to_vec();
        for key in [
            "affiliation",
            "role",
            "orcid",
            "language",
            "translated-title",
            "short-title",
            "keyword",
            "url",
            "rights",
            "notes",
            "research-notes",
            "cited-doi",
            "cited-pmid",
            "cited-id",
        ] {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        Self {
            collapsed: false,
            show_empty: true,
            fields: keys
                .into_iter()
                .map(|key| Choice { key, enabled: true })
                .collect(),
        }
    }

    pub(crate) fn offered(&self) -> Vec<&'static str> {
        self.fields
            .iter()
            .filter(|field| field.enabled)
            .map(|field| field.key)
            .collect()
    }

    pub(crate) fn saved(&self) -> SavedEditor {
        SavedEditor {
            collapsed: self.collapsed,
            show_empty: self.show_empty,
            fields: self
                .fields
                .iter()
                .map(|f| format!("{}{}", if f.enabled { "" } else { "-" }, f.key))
                .collect(),
        }
    }

    pub(crate) fn restore(kind: ReferenceKind, saved: &SavedEditor) -> Option<Self> {
        let mut layout = Layout::new(kind);
        layout.collapsed = saved.collapsed;
        layout.show_empty = saved.show_empty;
        let parts = &saved.fields;
        let mut remaining = std::mem::take(&mut layout.fields);
        for token in parts {
            let (key, enabled) = token
                .strip_prefix('-')
                .map_or((token.as_str(), true), |key| (key, false));
            let index = remaining.iter().position(|field| field.key == key)?;
            let mut field = remaining.remove(index);
            field.enabled = enabled;
            layout.fields.push(field);
        }
        // Keep new standard fields available after an application update.
        layout.fields.extend(remaining);
        Some(layout)
    }
}
