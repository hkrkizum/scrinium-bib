//! Public CSL inputs that cannot be represented losslessly as native Word fields.
//! This allowlist must also be enforced when reading an untrusted document.

use reference_domain::{Author, Bibliography, MetadataField, ReferenceKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Details {
    kind: Option<String>,
    container: Option<String>,
    pmid: Option<String>,
    groups: Vec<usize>,
    fields: Vec<(String, String)>,
}

const FIELDS: &[&str] = &[
    "journal-abbreviation",
    "short-title",
    "article-number",
    "chapter",
    "start-page",
    "editor",
    "translator",
    "language",
    "print-date",
    "publication-date",
    "epub-date",
    "access-date",
    "book-title",
    "proceedings-title",
    "website-title",
    "repository",
    "university",
    "institution",
    "degree",
    "report-number",
    "document-number",
    "pmcid",
    "conference-name",
    "conference-location",
    "conference-date",
    "issn",
    "isbn",
];

pub(crate) fn text(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= 16384
        && !value
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
}

impl Details {
    pub(crate) fn collect(
        b: &Bibliography,
        native_kind: ReferenceKind,
        has_container: bool,
    ) -> Self {
        let mut details = Self {
            kind: (b.kind != native_kind).then(|| b.kind.as_str().to_owned()),
            container: b.container_title.clone().filter(|_| !has_container),
            pmid: b.pmid.clone(),
            ..Self::default()
        };
        if b.authors.len() > 1 {
            for (index, author) in b.authors.iter().enumerate() {
                if matches!(author, Author::Organization(_)) {
                    details.groups.push(index);
                }
            }
        }
        for field in &b.metadata {
            if field.author.is_none()
                && FIELDS.contains(&field.name.as_str())
                && !field.value.trim().is_empty()
            {
                details
                    .fields
                    .push((field.name.clone(), field.value.trim().to_owned()));
            }
        }
        details
    }

    pub(crate) fn empty(&self) -> bool {
        self == &Self::default()
    }

    pub(crate) fn valid(&self, authors: &[(String, String)], has_container: bool) -> bool {
        self.kind
            .as_deref()
            .is_none_or(|k| ReferenceKind::from_code(k).is_some())
            && self
                .container
                .as_deref()
                .is_none_or(|s| !has_container && text(s))
            && self.pmid.as_deref().is_none_or(text)
            && self.groups.windows(2).all(|w| w[0] < w[1])
            && self.groups.iter().all(|index| {
                authors
                    .get(*index)
                    .is_some_and(|(_, given)| given.is_empty())
            })
            && self
                .fields
                .iter()
                .all(|(k, v)| FIELDS.contains(&k.as_str()) && text(v))
    }

    pub(crate) fn fingerprint(&self, item: &mut impl FnMut(&str)) {
        if !self.empty() {
            item("Scrinium:3");
            for value in [&self.kind, &self.container, &self.pmid] {
                item(value.as_deref().unwrap_or_default());
            }
            for index in &self.groups {
                item(&index.to_string());
            }
            item("");
            for (key, value) in &self.fields {
                item(key);
                item(value);
            }
        }
    }

    pub(crate) fn apply(&self, b: &mut Bibliography) {
        if let Some(kind) = self.kind.as_deref().and_then(ReferenceKind::from_code) {
            b.kind = kind;
        }
        if self.container.is_some() {
            b.container_title.clone_from(&self.container);
        }
        b.pmid.clone_from(&self.pmid);
        for &index in &self.groups {
            if let Some(Author::Person { family, .. }) = b.authors.get(index) {
                b.authors[index] = Author::Organization(family.clone());
            }
        }
        // Word has a single untyped StandardNumber slot. If the exact inputs
        // are present, avoid introducing the wrong type on a fallback.
        if self
            .fields
            .iter()
            .any(|(k, _)| matches!(k.as_str(), "isbn" | "issn"))
        {
            b.metadata
                .retain(|f| !matches!(f.name.as_str(), "isbn" | "issn"));
        }
        b.metadata
            .extend(self.fields.iter().map(|(name, value)| MetadataField {
                name: name.clone(),
                value: value.clone(),
                author: None,
            }));
    }
}
