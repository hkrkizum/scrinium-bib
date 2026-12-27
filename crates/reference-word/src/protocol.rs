//! Explicit data contract shared by the picker and the Word apartment.
//! The pipe authenticates the peers. A response only answers its own request.

use reference_domain::{Author, Reference};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const VERSION: u16 = 2;
const LIMIT: usize = 128 * 1024;
const INVALID: &str = "Invalid Word request or response";

/// A correction requires an additional approval in the Word apartment.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Mode {
    /// Choose a source to cite.
    Insert,
    /// Compare a source already cited in this document.
    Correct,
    /// Edit exactly the selected native field.
    Edit,
    /// Open an attachment belonging to a verified field.
    Pdf,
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
    cluster: Option<Cluster>,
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
    /// An ordered group for insertion or replacement.
    Cite(Cluster),
    /// No document edit is authorized by this response.
    Opened,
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
        Self::build(id, mode, document, position, None)
    }

    /// Bind an edit or attachment request to the current field's public data.
    pub fn existing(
        id: u64,
        mode: Mode,
        document: &str,
        position: u32,
        cluster: Cluster,
    ) -> Result<Self, &'static str> {
        Self::build(id, mode, document, position, Some(cluster))
    }

    /// Original field contents, only for operations on an existing citation.
    pub fn cluster(&self) -> Option<&Cluster> {
        self.cluster.as_ref()
    }

    fn build(
        id: u64,
        mode: Mode,
        document: &str,
        position: u32,
        cluster: Option<Cluster>,
    ) -> Result<Self, &'static str> {
        let request = Self {
            cluster,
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
        if matches!(self.mode, Mode::Edit | Mode::Pdf) != self.cluster.is_some() {
            return Err(INVALID);
        }
        if let Some(c) = &self.cluster {
            c.validate()?;
        }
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
    fn check_choice(&self, choice: &Choice) -> Result<(), &'static str> {
        match (self.mode, choice) {
            (_, Choice::Unavailable | Choice::Cancelled) | (Mode::Pdf, Choice::Opened) => Ok(()),
            (Mode::Insert | Mode::Correct, Choice::Selected(work)) => work.validate(),
            (Mode::Edit | Mode::Insert, Choice::Cite(cluster)) => {
                cluster.validate()?;
                if self
                    .cluster
                    .as_ref()
                    .is_some_and(|old| old.works[0].library != cluster.works[0].library)
                {
                    return Err(INVALID);
                }
                Ok(())
            }
            _ => Err(INVALID),
        }
    }
    /// Bind the result to this exact request.
    pub fn answer(&self, choice: &Choice) -> Result<Vec<u8>, &'static str> {
        self.validate()?;
        self.check_choice(choice)?;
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
        self.check_choice(&answer.choice)?;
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
        // Only one standard number fits in a Word source. Prefer a serial's
        // ISSN and a book's ISBN. A DOI belongs in a separate resolver URL.
        let numbers = match kind {
            "JournalArticle" | "ArticleInAPeriodical" => ["issn", "isbn"],
            _ => ["isbn", "issn"],
        };
        for (source, dest) in [
            ("volume", "Volume"),
            ("issue", "Issue"),
            ("pages", "Pages"),
            ("publisher", "Publisher"),
            ("place", "City"),
            ("edition", "Edition"),
            ("url", "URL"),
            (numbers[0], "StandardNumber"),
            (numbers[1], "StandardNumber"),
        ] {
            if let Some(f) = b.metadata.iter().find(|f| {
                f.author.is_none()
                    && f.name == source
                    && !f.value.trim().is_empty()
                    && (dest != "URL" || public_url(&f.value))
            }) {
                fields.entry(dest.into()).or_insert_with(|| f.value.clone());
            }
        }
        if !fields.contains_key("URL")
            && let Some(url) = b.doi.as_deref().and_then(doi_url)
        {
            fields.insert("URL".into(), url);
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

// Only construct links from unambiguous DOI paths. Reject query strings,
// fragments and relative segments instead of changing the identifier.
fn doi_url(value: &str) -> Option<String> {
    let value = value.trim();
    let doi = [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
        "doi:",
    ]
    .into_iter()
    .find_map(|prefix| {
        let (head, tail) = value.split_at_checked(prefix.len())?;
        head.eq_ignore_ascii_case(prefix).then(|| tail.trim())
    })
    .unwrap_or(value);
    let (registry, suffix) = doi.strip_prefix("10.")?.split_once('/')?;
    if !(4..=9).contains(&registry.len())
        || !registry.bytes().all(|b| b.is_ascii_digit())
        || suffix
            .split('/')
            .any(|segment| matches!(segment, "" | "." | ".."))
        || !suffix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:/".contains(&b))
    {
        return None;
    }
    Some(format!("https://doi.org/{doi}"))
}

fn public_url(value: &str) -> bool {
    ["https://", "http://"].iter().any(|prefix| {
        value
            .strip_prefix(prefix)
            .is_some_and(|s| !s.is_empty() && !s.contains('@'))
    })
}

/// Native Word modifiers apply once to the entire field.
#[derive(Default, Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Options {
    /// Cited page or range.
    pub page: String,
    /// Literal before this citation.
    pub prefix: String,
    /// Literal after this citation.
    pub suffix: String,
    /// Word suppress-author switch.
    pub suppress_author: bool,
    /// Word suppress-year switch.
    pub suppress_year: bool,
    /// Word suppress-title switch.
    pub suppress_title: bool,
}
impl Options {
    /// Keep literal text separate from the field instruction grammar.
    pub fn validate(&self) -> Result<(), &'static str> {
        for value in [&self.page, &self.prefix, &self.suffix] {
            if value.chars().count() > 96
                || value
                    .chars()
                    .any(|c| c.is_control() || matches!(c, '"' | '\\' | '\u{fffe}' | '\u{ffff}'))
            {
                return Err(INVALID);
            }
        }
        Ok(())
    }
}

/// Ordered, occurrence-local selection from a single library.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Cluster {
    /// Public works, each referenced at most once.
    pub works: Vec<Work>,
    /// Field-level formatting for this site only.
    pub options: Options,
}

impl Cluster {
    /// Reject empty, oversized, duplicate, or mixed-library selections.
    pub fn validate(&self) -> Result<(), &'static str> {
        self.options.validate()?;
        if !(1..=20).contains(&self.works.len()) {
            return Err(INVALID);
        }
        let mut ids = std::collections::HashSet::new();
        for work in &self.works {
            work.validate()?;
            if work.library != self.works[0].library || !ids.insert(work.id) {
                return Err(INVALID);
            }
        }
        Ok(())
    }
}

impl Work {
    /// Recover only public fields under a document-local ID. Never restore a
    /// database key, path or private notes from an untrusted document.
    pub fn reference(&self, id: reference_domain::ReferenceId) -> Result<Reference, &'static str> {
        use reference_domain::{Bibliography, CitationKey, MetadataField, ReferenceKind::*};
        self.validate()?;
        if id.0 <= 0 {
            return Err(INVALID);
        }
        let field = |key: &str| self.fields.get(key).cloned();
        let kind = match field("SourceType").as_deref() {
            Some("JournalArticle") => JournalArticle,
            Some("ArticleInAPeriodical") => MagazineArticle,
            Some("Book") => Book,
            Some("BookSection") => Chapter,
            Some("Report") => Report,
            Some("ConferenceProceedings") => ConferencePaper,
            Some("InternetSite") => WebPage,
            _ => Other,
        };
        let authors = match &self.corporate {
            Some(name) => vec![Author::Organization(name.clone())],
            None => self
                .authors
                .iter()
                .map(|(family, given)| Author::Person {
                    family: family.clone(),
                    given: given.clone(),
                })
                .collect(),
        };
        let year = field("Year")
            .map(|v| v.parse::<i32>().map_err(|_| INVALID))
            .transpose()?;
        let serial = matches!(kind, JournalArticle | MagazineArticle);
        let mut metadata = Vec::new();
        let mut doi = None;
        for (key, value) in &self.fields {
            let name = match key.as_str() {
                "URL"
                    if value.starts_with("https://doi.org/")
                        && doi_url(value).as_ref() == Some(value) =>
                {
                    doi = value.strip_prefix("https://doi.org/").map(str::to_owned);
                    continue;
                }
                "URL" => "url",
                "StandardNumber" if serial => "issn",
                "StandardNumber" => "isbn",
                "City" => "place",
                "Volume" => "volume",
                "Pages" => "pages",
                "Issue" => "issue",
                "Publisher" => "publisher",
                "Edition" => "edition",
                _ => continue,
            };
            metadata.push(MetadataField {
                name: name.into(),
                value: value.clone(),
                author: None,
            });
        }
        Ok(Reference {
            id,
            citation_key: CitationKey::new(format!("Word{}", id.0)).ok_or(INVALID)?,
            bibliography: Bibliography {
                kind,
                title: field("Title").ok_or(INVALID)?,
                authors,
                year,
                container_title: [
                    "JournalName",
                    "BookTitle",
                    "PeriodicalTitle",
                    "ConferenceName",
                ]
                .into_iter()
                .find_map(field),
                doi,
                pmid: None,
                abstract_text: None,
                metadata,
            },
        })
    }
}
