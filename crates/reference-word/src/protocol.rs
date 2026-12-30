//! Public Word bibliography data stored in DOCX sources and CSL snapshots.

mod details;

use self::details::{Details, text};
use reference_domain::{Author, Reference, ReferenceKind, public_link};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const INVALID: &str = "Invalid Word source or field options";

/// Public native fields and the additional public data needed by CSL.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Work {
    pub(crate) library: String,
    pub(crate) id: i64,
    pub(crate) authors: Vec<(String, String)>,
    pub(crate) corporate: Option<String>,
    pub(crate) fields: BTreeMap<String, String>,
    // Word has only one URL. Store a separate identifier when that slot
    // belongs to a publisher, retaining the legacy DOI-only representation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) doi: Option<String>,
    #[serde(default, skip_serializing_if = "Details::empty")]
    pub(crate) details: Details,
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
        Self::for_review(library, reference).map(|(work, _)| work)
    }

    /// Create a public work and flag DOI problems or credential-bearing links.
    /// Never include superseded or private URLs in a new manuscript source.
    pub fn for_review(library: &str, reference: &Reference) -> Result<(Self, bool), &'static str> {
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
        // ISSN and a book's ISBN.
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
            (numbers[0], "StandardNumber"),
            (numbers[1], "StandardNumber"),
        ] {
            if let Some(f) = b
                .metadata
                .iter()
                .find(|f| f.author.is_none() && f.name == source && !f.value.trim().is_empty())
            {
                fields.entry(dest.into()).or_insert_with(|| f.value.clone());
            }
        }
        let (doi, publisher, conflict) = links(b);
        let separate = if let Some(url) = publisher {
            fields.insert("URL".into(), url.to_owned());
            doi.map(str::to_owned)
        } else if doi.is_some_and(|v| v.contains(['<', '>'])) {
            // Legacy identifiers can contain literal angle brackets. Keep
            // the public identifier in the escaped marker, never a raw URL.
            doi.map(str::to_owned)
        } else {
            if let Some(value) = doi {
                fields.insert("URL".into(), format!("https://doi.org/{value}"));
            }
            None
        };
        let mut work = Self {
            library: library.into(),
            id: reference.id.0,
            fields,
            doi: separate,
            details: Details::default(),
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
        work.details = Details::collect(b, work.native_kind(), work.container().is_some());
        work.validate()?;
        Ok((work, conflict))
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
            || self.fields.get("URL").is_some_and(|v| link(v).is_none())
            || self.doi.as_deref().is_some_and(|doi| {
                identifier(doi) != Some(doi)
                    || match self.fields.get("URL").and_then(|url| link(url)) {
                        Some(Link::Publisher(_)) => false,
                        None => !doi.contains(['<', '>']),
                        Some(Link::Resolver(_)) => true,
                    }
            })
            || !self
                .details
                .valid(&self.authors, self.container().is_some())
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
/// Whether a DOI or URL requires review before publication.
pub fn doi_conflict(b: &reference_domain::Bibliography) -> bool {
    links(b).2
}

fn links(b: &reference_domain::Bibliography) -> (Option<&str>, Option<&str>, bool) {
    let supplied = b.doi.as_deref().filter(|v| !v.trim().is_empty());
    let explicit = supplied.and_then(identifier);
    let mut publisher = None;
    let mut resolver = None;
    // An unusable explicit identifier is not permission to publish an
    // unrelated resolver. Show a warning even when no replacement is safe.
    let mut conflict = supplied.is_some() && explicit.is_none();
    for f in b
        .metadata
        .iter()
        .filter(|f| f.author.is_none() && f.name == "url")
    {
        if reference_domain::public_link::has_credentials(f.value.trim()) {
            conflict = true;
            continue;
        }
        let value = f.value.trim();
        match classify(value) {
            Some(Link::Publisher(url)) if publisher.is_none() => publisher = Some(url),
            Some(Link::Resolver(doi)) => {
                conflict |= public_link::resolver_conflicts(explicit, doi);
                if identifier(doi) == Some(doi) {
                    resolver.get_or_insert(doi);
                }
            }
            // A rejected parameter (e.g. an email address) must not hide
            // an otherwise recognisable DOI conflict or become exportable.
            None => {
                if let Some((base, _)) = value.split_once(['?', '#'])
                    && let Some(Link::Resolver(path)) = classify(base)
                {
                    conflict |= public_link::resolver_conflicts(explicit, path);
                }
            }
            _ => {}
        }
    }
    let doi = if supplied.is_some() {
        explicit
    } else {
        resolver
    };
    (doi, publisher, conflict)
}

fn identifier(value: &str) -> Option<&str> {
    if public_link::has_credentials(value) {
        return None;
    }
    let doi = public_link::bare_doi(value);
    let (registry, suffix) = doi.strip_prefix("10.")?.split_once('/')?;
    if doi.len() > 16384 - "https://doi.org/".len()
        || !(4..=9).contains(&registry.len())
        || !registry.bytes().all(|b| b.is_ascii_digit())
        || !valid_suffix(suffix)
    {
        return None;
    }
    Some(doi)
}

// Keep encoded separators verbatim. Reject malformed escapes, traversal
// (including an encoded dot or slash), controls and nested encoding.
fn valid_suffix(mut value: &str) -> bool {
    let mut segment = String::new();
    while let Some(&b) = value.as_bytes().first() {
        if !b.is_ascii() {
            return false;
        }
        value = &value[1..];
        let ch = if b == b'%' {
            let Some((digits, rest)) = value.split_at_checked(2) else {
                return false;
            };
            let Ok(decoded) = u8::from_str_radix(digits, 16) else {
                return false;
            };
            value = rest;
            decoded
        } else {
            b
        };
        if ch == b'/' {
            if matches!(segment.as_str(), "" | "." | "..") {
                return false;
            }
            segment.clear();
        } else if ch.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:<>".contains(&ch) {
            segment.push(char::from(ch));
        } else {
            return false;
        }
    }
    !matches!(segment.as_str(), "" | "." | "..")
}

enum Link<'a> {
    Publisher(&'a str),
    Resolver(&'a str),
}

// Accept ordinary public HTTP(S) links only. A malformed resolver is never
// treated as an unrelated publisher link, even if it contains a query string.
fn link(value: &str) -> Option<Link<'_>> {
    match classify(value)? {
        Link::Resolver(path) if identifier(path) != Some(path) => None,
        accepted => Some(accepted),
    }
}

// Preserve the complete path for conflict checks before applying native
// Word's more restrictive rules for embedding a DOI as a link.
fn classify(value: &str) -> Option<Link<'_>> {
    let (scheme, rest) = value.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        || !text(value)
        || value.contains(['@', '\\', '<', '>', '"'])
        || value.chars().any(char::is_whitespace)
    {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if let Some(ip) = authority.strip_prefix('[') {
        let (ip, port) = ip.split_once(']')?;
        ip.parse::<std::net::Ipv6Addr>().ok()?;
        if !port.is_empty() {
            port.strip_prefix(':')?.parse::<u16>().ok()?;
        }
        return Some(Link::Publisher(value));
    }
    let host = if let Some((host, port)) = authority.split_once(':') {
        port.parse::<u16>().ok()?;
        host
    } else {
        authority
    };
    let host = host.strip_suffix('.').unwrap_or(host);
    if host
        .split('.')
        .any(|part| part.is_empty() || !part.chars().all(|c| c.is_alphanumeric() || c == '-'))
    {
        return None;
    }
    if public_link::is_doi_resolver(host) {
        let path = rest.strip_prefix(authority)?.strip_prefix('/')?;
        return Some(Link::Resolver(path));
    }
    Some(Link::Publisher(value))
}

/// Native Word modifiers apply once to the entire field.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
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

impl Work {
    fn native_kind(&self) -> ReferenceKind {
        use reference_domain::ReferenceKind::*;
        match self.fields.get("SourceType").map(String::as_str) {
            Some("JournalArticle") => JournalArticle,
            Some("ArticleInAPeriodical") => MagazineArticle,
            Some("Book") => Book,
            Some("BookSection") => Chapter,
            Some("Report") => Report,
            Some("ConferenceProceedings") => ConferencePaper,
            Some("InternetSite") => WebPage,
            _ => Other,
        }
    }

    fn container(&self) -> Option<&String> {
        [
            "JournalName",
            "BookTitle",
            "PeriodicalTitle",
            "ConferenceName",
        ]
        .into_iter()
        .find_map(|k| self.fields.get(k))
    }

    /// Recover only public fields under a document-local ID. Never restore a
    /// database key, path or private notes from an untrusted document.
    pub fn reference(&self, id: reference_domain::ReferenceId) -> Result<Reference, &'static str> {
        use reference_domain::{Bibliography, CitationKey, MetadataField, ReferenceKind::*};
        self.validate()?;
        if id.0 <= 0 {
            return Err(INVALID);
        }
        let field = |key: &str| self.fields.get(key).cloned();
        let kind = self.native_kind();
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
        let mut doi = self.doi.clone();
        for (key, value) in &self.fields {
            let name = match key.as_str() {
                "URL" => match link(value).ok_or(INVALID)? {
                    Link::Resolver(id) => {
                        doi = Some(id.to_owned());
                        continue;
                    }
                    Link::Publisher(_) => "url",
                },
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
        let mut bibliography = Bibliography {
            kind,
            title: field("Title").ok_or(INVALID)?,
            authors,
            year,
            container_title: self.container().cloned(),
            doi,
            pmid: None,
            abstract_text: None,
            metadata,
        };
        self.details.apply(&mut bibliography);
        Ok(Reference {
            id,
            citation_key: CitationKey::new(format!("Word{}", id.0)).ok_or(INVALID)?,
            bibliography,
        })
    }
}
