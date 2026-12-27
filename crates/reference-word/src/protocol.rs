//! Explicit data contract shared by the picker and the Word apartment.
//! The pipe authenticates the peers. A response only answers its own request.

use reference_domain::{Author, Reference};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const VERSION: u16 = 1;
const LIMIT: usize = 128 * 1024;
const INVALID: &str = "Invalid Word request or response";

/// A correction requires an additional approval in the Word apartment.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Mode {
    /// Choose a source to cite.
    Insert,
    /// Compare a source already cited in this document.
    Correct,
}

/// One request. No path, manuscript text or arbitrary command is accepted.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Request {
    version: u16,
    id: u64,
    mode: Mode,
    document: String,
    position: u32,
}

/// The only replies accepted from a single-use picker process.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Choice {
    /// The user closed the window or pressed Escape.
    Cancelled,
    /// The library is missing or the record cannot be exported.
    Unavailable,
    /// Only the public bibliographic subset crosses the pipe.
    Selected(Work),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    request: Request,
    choice: Choice,
}

fn encode(message: &impl Serialize) -> Result<Vec<u8>, &'static str> {
    let bytes = serde_json::to_vec(message).map_err(|_| INVALID)?;
    (bytes.len() <= LIMIT).then_some(bytes).ok_or(INVALID)
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, &'static str> {
    if bytes.len() > LIMIT {
        return Err(INVALID);
    }
    serde_json::from_slice(bytes).map_err(|_| INVALID)
}

fn text(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= 16384
        && !value
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
}

impl Request {
    /// Describe the displayed destination. The actual COM identity stays in Word.
    pub fn new(id: u64, mode: Mode, document: &str, position: u32) -> Result<Self, &'static str> {
        let request = Self {
            version: VERSION,
            id,
            mode,
            document: document.into(),
            position,
        };
        request.validate()?;
        Ok(request)
    }

    fn validate(&self) -> Result<(), &'static str> {
        if self.version != VERSION
            || self.id == 0
            || self.document.len() > 1024
            || !text(&self.document)
            || self.document.contains(['/', '\\'])
            || self.position > i32::MAX as u32
        {
            return Err(INVALID);
        }
        Ok(())
    }

    /// Document display name for the picker.
    pub fn document(&self) -> &str {
        &self.document
    }
    /// Main-story character position.
    pub fn position(&self) -> u32 {
        self.position
    }
    /// Distinguish selection for insertion from comparison.
    pub fn mode(&self) -> Mode {
        self.mode
    }
    /// Serialize one bounded request.
    pub fn encode(&self) -> Result<Vec<u8>, &'static str> {
        self.validate()?;
        encode(self)
    }
    /// Reject unknown protocol versions and invalid destinations.
    pub fn decode(bytes: &[u8]) -> Result<Self, &'static str> {
        let request: Self = decode(bytes)?;
        request.validate()?;
        Ok(request)
    }
    /// Bind the result to this exact request.
    pub fn answer(&self, choice: &Choice) -> Result<Vec<u8>, &'static str> {
        self.validate()?;
        if let Choice::Selected(work) = choice {
            work.validate()?;
        }
        encode(&Answer {
            request: self.clone(),
            choice: choice.clone(),
        })
    }
    /// Verify correlation before passing a choice to the document planner.
    pub fn accept(&self, bytes: &[u8]) -> Result<Choice, &'static str> {
        let answer: Answer = decode(bytes)?;
        if answer.request != *self {
            return Err(INVALID);
        }
        if let Choice::Selected(work) = &answer.choice {
            work.validate()?;
        }
        Ok(answer.choice)
    }
}

/// Only fields explicitly mapped to the Word bibliography schema.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Work {
    pub(crate) library: String,
    pub(crate) id: i64,
    pub(crate) authors: Vec<(String, String)>,
    pub(crate) corporate: Option<String>,
    pub(crate) fields: BTreeMap<String, String>,
}

const KINDS: &[&str] = &[
    "JournalArticle",
    "ArticleInAPeriodical",
    "Book",
    "BookSection",
    "Report",
    "InternetSite",
    "ConferenceProceedings",
    "Misc",
];
const FIELDS: &[&str] = &[
    "SourceType",
    "Title",
    "JournalName",
    "BookTitle",
    "PeriodicalTitle",
    "Year",
    "Volume",
    "Issue",
    "Pages",
    "Publisher",
    "City",
    "Edition",
    "URL",
    "StandardNumber",
    "ConferenceName",
];

impl Work {
    /// Create an export from a selected reference. No implicit metadata passthrough.
    pub fn new(library: &str, reference: &Reference) -> Result<Self, &'static str> {
        use reference_domain::ReferenceKind::*;
        let b = &reference.bibliography;
        let (kind, container) = match b.kind {
            JournalArticle | ElectronicArticle => ("JournalArticle", "JournalName"),
            MagazineArticle | NewspaperArticle | Serial => {
                ("ArticleInAPeriodical", "PeriodicalTitle")
            }
            Book | EditedBook | ElectronicBook => ("Book", ""),
            Chapter | ElectronicBookSection => ("BookSection", "BookTitle"),
            Report | Thesis | GovernmentDocument => ("Report", ""),
            ConferencePaper | ConferenceProceeding => ("ConferenceProceedings", "ConferenceName"),
            WebPage | BlogPost => ("InternetSite", ""),
            _ => ("Misc", ""),
        };
        let mut fields = BTreeMap::from([
            ("SourceType".into(), kind.into()),
            ("Title".into(), b.title.clone()),
        ]);
        if let Some(value) = b.container_title.as_ref().filter(|_| !container.is_empty()) {
            fields.insert(container.into(), value.clone());
        }
        if let Some(year) = b.year {
            fields.insert("Year".into(), year.to_string());
        }
        if let Some(doi) = &b.doi {
            fields.insert("StandardNumber".into(), doi.clone());
        }
        for (source, dest) in [
            ("volume", "Volume"),
            ("issue", "Issue"),
            ("pages", "Pages"),
            ("publisher", "Publisher"),
            ("place", "City"),
            ("edition", "Edition"),
            ("url", "URL"),
            ("isbn", "StandardNumber"),
        ] {
            if let Some(f) = b
                .metadata
                .iter()
                .find(|f| f.author.is_none() && f.name == source && !f.value.trim().is_empty())
            {
                if dest == "URL" && !public_url(&f.value) {
                    continue;
                }
                fields.entry(dest.into()).or_insert_with(|| f.value.clone());
            }
        }
        let mut work = Self {
            library: library.into(),
            id: reference.id.0,
            fields,
            authors: vec![],
            corporate: None,
        };
        for author in &b.authors {
            match author {
                Author::Person { family, given } => {
                    work.authors.push((family.clone(), given.clone()))
                }
                Author::Organization(name) if b.authors.len() == 1 => {
                    work.corporate = Some(name.clone())
                }
                Author::Organization(name) => work.authors.push((name.clone(), String::new())),
            }
        }
        work.validate()?;
        Ok(work)
    }

    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        if self.library.len() != 32
            || !self.library.bytes().all(|b| b.is_ascii_hexdigit())
            || self.id <= 0
            || !self
                .fields
                .get("SourceType")
                .is_some_and(|t| KINDS.contains(&t.as_str()))
            || !self.fields.contains_key("Title")
            || self
                .fields
                .iter()
                .any(|(k, v)| !FIELDS.contains(&k.as_str()) || !text(v))
            || self.fields.get("URL").is_some_and(|v| !public_url(v))
            || self.authors.len() > 1000
            || self
                .authors
                .iter()
                .any(|(f, g)| !text(f) || (!g.is_empty() && !text(g)))
            || self
                .corporate
                .as_ref()
                .is_some_and(|n| !text(n) || !self.authors.is_empty())
        {
            return Err(INVALID);
        }
        Ok(())
    }
}

fn public_url(value: &str) -> bool {
    ["https://", "http://"].iter().any(|prefix| {
        value
            .strip_prefix(prefix)
            .is_some_and(|s| !s.is_empty() && !s.contains('@'))
    })
}
