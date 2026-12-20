use std::error::Error;

use reference_domain::{Author, Bibliography, ReferenceKind};
use serde::Deserialize;

pub(super) type TestResult<T = ()> = Result<T, Box<dyn Error>>;

#[derive(Deserialize)]
pub(super) struct Fixture {
    pub(super) id: String,
    #[serde(rename = "type")]
    kind: FixtureKind,
    title: String,
    author: Vec<FixtureAuthor>,
    issued: Issued,
    #[serde(rename = "container-title")]
    journal: Option<String>,
}

#[derive(Deserialize)]
enum FixtureKind {
    #[serde(rename = "article-journal")]
    JournalArticle,
    #[serde(rename = "report")]
    Report,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum FixtureAuthor {
    Person { family: String, given: String },
    Group { literal: String },
}

#[derive(Deserialize)]
struct Issued {
    #[serde(rename = "date-parts")]
    parts: [[i32; 1]; 1],
}

pub(super) fn fixtures() -> TestResult<[Fixture; 3]> {
    Ok(serde_json::from_str(include_str!(
        "../../../../tests/fixtures/references.json"
    ))?)
}

impl Fixture {
    pub(super) fn bibliography(&self) -> Bibliography {
        let authors = self
            .author
            .iter()
            .map(|author| match author {
                FixtureAuthor::Person { family, given } => Author::Person {
                    family: family.clone(),
                    given: given.clone(),
                },
                FixtureAuthor::Group { literal } => Author::Organization(literal.clone()),
            })
            .collect();
        Bibliography {
            kind: match self.kind {
                FixtureKind::JournalArticle => ReferenceKind::JournalArticle,
                FixtureKind::Report => ReferenceKind::Report,
            },
            title: self.title.clone(),
            authors,
            year: Some(self.issued.parts[0][0]),
            container_title: self.journal.clone(),
            doi: None,
            pmid: None,
            abstract_text: None,
            metadata: Vec::new(),
        }
    }
}
