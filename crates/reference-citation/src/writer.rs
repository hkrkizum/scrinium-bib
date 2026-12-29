//! The portable subset of a library record used by the Writer extension.
//! Neither document-supplied code nor arbitrary CSL paths are accepted.
use crate::{
    BUILTINS, Cite, RichText, Run,
    document::{self, Site},
};
use reference_domain::{
    Author, Bibliography, CitationKey, MetadataField, Reference, ReferenceId, ReferenceKind,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const FIELDS: &[&str] = &[
    "volume",
    "issue",
    "journal-abbreviation",
    "pages",
    "start-page",
    "article-number",
    "publisher",
    "place",
    "edition",
    "editor",
    "translator",
    "chapter",
    "short-title",
    "book-title",
    "conference-date",
    "conference-location",
    "conference-name",
    "proceedings-title",
    "language",
    "website-title",
    "access-date",
    "publication-date",
    "electronic-publication-date",
    "isbn",
    "issn",
    "pmcid",
    "university",
    "institution",
    "repository",
    "report-number",
    "document-number",
    "degree",
];

fn allowed(key: &str, value: &str) -> bool {
    FIELDS.contains(&key)
        || (key == "url"
            && url::Url::parse(value).is_ok_and(|url| {
                matches!(url.scheme(), "https" | "http")
                    && url.username().is_empty()
                    && url.password().is_none()
            }))
}

/// Public, bibliographic fields only. Never serialize the library path, notes,
/// attachments, affiliations, original import text, or the abstract.
#[derive(Serialize, Deserialize, Clone, Debug, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// Meaningful only within a verified library.
    pub id: i64,
    /// The original library citation key, independent of project aliases.
    pub key: String,
    kind: String,
    title: String,
    authors: Vec<(String, Option<String>)>,
    year: Option<i32>,
    journal: Option<String>,
    doi: Option<String>,
    pmid: Option<String>,
    fields: Vec<(String, String)>,
}

impl From<&Reference> for Record {
    fn from(work: &Reference) -> Self {
        let b = &work.bibliography;
        Self {
            id: work.id.0,
            key: work.citation_key.as_str().into(),
            kind: b.kind.as_str().into(),
            title: b.title.clone(),
            year: b.year,
            authors: b
                .authors
                .iter()
                .map(|a| match a {
                    Author::Person { family, given } => (family.clone(), Some(given.clone())),
                    Author::Organization(name) => (name.clone(), None),
                })
                .collect(),
            journal: b.container_title.clone(),
            doi: b.doi.clone(),
            pmid: b.pmid.clone(),
            fields: b
                .metadata
                .iter()
                .filter(|m| m.author.is_none() && allowed(&m.name, &m.value))
                .map(|m| (m.name.clone(), m.value.clone()))
                .collect(),
        }
    }
}

impl Record {
    fn reference(&self) -> Result<Reference, &'static str> {
        if self.id <= 0 || self.fields.iter().any(|(k, v)| !allowed(k, v)) {
            return Err("record");
        }
        Ok(Reference {
            id: ReferenceId(self.id),
            citation_key: CitationKey::new(self.key.clone()).ok_or("key")?,
            bibliography: Bibliography {
                kind: ReferenceKind::from_code(&self.kind).ok_or("kind")?,
                title: self.title.clone(),
                year: self.year,
                container_title: self.journal.clone(),
                authors: self
                    .authors
                    .iter()
                    .map(|(family, given)| match given {
                        Some(given) => Author::Person {
                            family: family.clone(),
                            given: given.clone(),
                        },
                        None => Author::Organization(family.clone()),
                    })
                    .collect(),
                doi: self.doi.clone(),
                pmid: self.pmid.clone(),
                abstract_text: None,
                metadata: self
                    .fields
                    .iter()
                    .map(|(k, v)| MetadataField {
                        name: k.clone(),
                        value: v.clone(),
                        author: None,
                    })
                    .collect(),
            },
        })
    }
}

/// A user-ordered citation group with a document-scoped mark number.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    id: u64,
    items: Vec<Item>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    id: i64,
    page: String,
}

fn runs(text: RichText) -> Vec<Value> {
    text.into_iter()
        .map(|run| {
            json!({
                "text":run.text,"bold":run.bold,"italic":run.italic,
                "superscript":run.superscript,"subscript":run.subscript,
            })
        })
        .collect()
}

/// Recalculate every range together. A style that loses a locator must not
/// replace the displayed citations. The bibliography is one multiline range.
pub fn render(style: &str, sources: &[Record], groups: Vec<Group>) -> Result<Value, &'static str> {
    let xml = match style {
        "nlm" => BUILTINS[0],
        "apa" => BUILTINS[1],
        "ama" => BUILTINS[2],
        "nature" => BUILTINS[3],
        "sist02" => BUILTINS[4],
        _ => return Err("style"),
    };
    if groups.len() > 10000
        || groups.iter().any(|g| {
            g.items.len() > 100
                || g.items
                    .iter()
                    .any(|i| i.page.len() > 256 || i.page.chars().any(char::is_control))
        })
    {
        return Err("group");
    }
    let sources = sources
        .iter()
        .map(Record::reference)
        .collect::<Result<Vec<_>, _>>()?;
    let sites = groups
        .into_iter()
        .map(|g| Site {
            id: g.id,
            prefix: String::new(),
            suffix: String::new(),
            items: g
                .items
                .into_iter()
                .map(|i| Cite {
                    id: ReferenceId(i.id),
                    page: (!i.page.is_empty()).then_some(i.page),
                })
                .collect(),
        })
        .collect::<Vec<_>>();
    let layout = document::render(xml, "en-US", &sources, &sites).map_err(|error| match error {
        document::Error::HiddenPage => "hidden-page",
        _ => "format",
    })?;
    let citations = layout
        .citations
        .into_iter()
        .map(|(_, r)| runs(r))
        .collect::<Vec<_>>();
    let mut bib = Vec::new();
    for (_, entry) in layout.bibliography {
        if !bib.is_empty() {
            bib.push(Run {
                text: "\n".into(),
                ..Run::default()
            });
        }
        bib.extend(entry);
    }
    Ok(json!({"citations":citations,"bibliography":runs(bib)}))
}
