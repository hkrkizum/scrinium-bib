//! Convert only explicitly selected bibliographic data to CSL JSON. Unknown
//! metadata keys may themselves contain private text and must not be echoed.
use crate::{Warning, mapping};
use hayagriva::types::Date;
use reference_domain::{Author, Bibliography, Reference, ReferenceKind as K};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    sync::LazyLock,
};
use url::Url;

type Row = Map<String, Value>;

/// CSL JSON supports several exact types that the local formatter approximates.
fn kind(source: K, warn: &mut impl FnMut(&str)) -> &'static str {
    use crate::mapping::Mapping::{Approximate, Direct, Unsupported};
    let mapping = match source {
        K::MagazineArticle => Direct("article-magazine"),
        K::DictionaryEntry => Direct("entry-dictionary"),
        K::ClassicalWork => Direct("classic"),
        K::Pamphlet => Direct("pamphlet"),
        K::Standard => Direct("standard"),
        K::Serial => Direct("periodical"),
        K::Dataset => Direct("dataset"),
        K::Bill => Direct("bill"),
        K::Hearing => Direct("hearing"),
        K::LegalRuleOrRegulation => Direct("regulation"),
        K::Statute => Direct("legislation"),
        K::Presentation => Direct("speech"),
        K::PersonalCommunication => Direct("personal_communication"),
        K::Email | K::Letter | K::InstantMessage => Approximate("personal_communication"),
        K::Interview => Direct("interview"),
        K::TelevisionEpisode | K::RadioBroadcast | K::TvBroadcast => Direct("broadcast"),
        K::Podcast => Approximate("broadcast"),
        K::Map => Direct("map"),
        K::Figure => Direct("figure"),
        _ => mapping::classification(source),
    };
    let target = match mapping {
        Direct(name) => return name,
        Approximate(name) => name,
        Unsupported => "document",
    };
    warn(&format!("Approximate type: {target}"));
    target
}

fn text(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

fn date_parts(date: Date) -> Value {
    // Hayagriva uses zero-based months and days; CSL uses one-based values.
    let mut parts = vec![date.year];
    parts.extend(
        [date.month, date.day]
            .into_iter()
            .flatten()
            .map(|n| i32::from(n) + 1),
    );
    json!({"date-parts": [parts]})
}

fn author(a: &Author) -> Value {
    match a {
        Author::Person { family, given } if given.trim().is_empty() => json!({"family": family}),
        Author::Person { family, given } => json!({"family":family,"given":given}),
        Author::Organization(name) => json!({"literal":name}),
    }
}

fn contributor(value: &str) -> Value {
    if let Some(org) = value.strip_suffix(',') {
        return json!({"literal": org.trim_end()});
    }
    if let Some((family, given)) = value.split_once(',')
        && !family.trim().is_empty()
        && !given.contains(',')
    {
        return json!({"family":family.trim(), "given":given.trim()});
    }
    json!({"literal": value})
}

fn identifiers(work: &Bibliography, row: &mut Row, warn: &mut impl FnMut(&str)) {
    if let Some(pmid) = text(work.pmid.as_deref()) {
        row.insert("PMID".into(), pmid.into());
    }
    if let Some(doi) = text(work.doi.as_deref()).map(mapping::bare_doi) {
        if let Some((prefix, suffix)) = doi.split_once('/')
            && let Some(registrant) = prefix.strip_prefix("10.")
            && !registrant.is_empty()
            && registrant.bytes().all(|b| b.is_ascii_digit())
            && !suffix.is_empty()
            && !doi.contains(char::is_whitespace)
            && !doi.contains(char::is_control)
        {
            row.insert("DOI".into(), doi.into());
        } else {
            warn("Invalid DOI");
        }
    }
}

#[derive(Default)]
struct Metadata<'a> {
    unexported: BTreeMap<&'a str, Vec<&'a str>>,
    omitted: BTreeSet<&'a str>,
    multiple: BTreeSet<&'a str>,
}

impl<'a> Metadata<'a> {
    fn new(work: &'a Bibliography) -> Self {
        let mut data = Self::default();
        if text(work.abstract_text.as_deref()).is_some() {
            data.omitted.insert("abstract");
        }
        for field in &work.metadata {
            if let Some(v) = text(Some(&field.value)) {
                if field.author.is_none() && public_field(&field.name) {
                    data.unexported.entry(&field.name).or_default().push(v);
                } else {
                    data.omitted.insert(&field.name);
                }
            }
        }
        data
    }

    fn take(&mut self, name: &'static str) -> Option<&'a str> {
        let values = self.unexported.remove(name)?;
        if values.len() > 1 {
            self.multiple.insert(name);
        }
        values.first().copied()
    }

    fn report(mut self, warn: &mut impl FnMut(&str)) {
        static KNOWN: LazyLock<HashSet<&str>> = LazyLock::new(|| {
            reference_domain::metadata_keys()
                .chain(["abstract"])
                .collect()
        });
        self.omitted.extend(self.unexported.into_keys());
        for (label, fields) in [
            ("Multiple values", self.multiple),
            ("Omitted fields", self.omitted),
        ] {
            if !fields.is_empty() {
                let names = fields
                    .iter()
                    .map(|key| KNOWN.get(key).copied().unwrap_or("other"))
                    .collect::<BTreeSet<_>>();
                warn(&format!(
                    "{label}: {}",
                    names.into_iter().collect::<Vec<_>>().join(", ")
                ));
            }
        }
    }

    fn names(&mut self, row: &mut Row) {
        for &(field, target) in NAMES {
            if let Some(names) = self.unexported.remove(field) {
                row.insert(
                    target.into(),
                    Value::Array(names.into_iter().map(contributor).collect()),
                );
            }
        }
    }

    fn dates(&mut self, work: &Bibliography, row: &mut Row, warn: &mut impl FnMut(&str)) {
        if let Some((date, key)) = mapping::publication_date(work, warn) {
            if let Some(key) = key {
                self.take(key);
            }
            row.insert("issued".into(), date_parts(date));
        } else {
            warn("Missing year");
        }
        for &(key, target, error) in DATES {
            if let Some(value) = self.take(key) {
                if let Some(date) = mapping::parse_date(value) {
                    row.insert(target.into(), date_parts(date));
                } else {
                    warn(error);
                }
            }
        }
    }

    fn fields(&mut self, work: &Bibliography, row: &mut Row, warn: &mut impl FnMut(&str)) {
        if let Some(container) = text(work.container_title.as_deref()) {
            row.insert("container-title".into(), container.into());
        }
        for (target, fields) in PUBLIC_FIELDS {
            if !row.contains_key(*target)
                && let Some(value) = fields.iter().find_map(|key| self.take(key))
            {
                row.insert((*target).into(), value.into());
            }
        }
        if let Some(value) = self.take("language") {
            let code = match value {
                "eng" => "en",
                "jpn" => "ja",
                _ => value,
            };
            row.insert("language".into(), code.into());
        }
        if let Some(value) = self.take("url") {
            if let Ok(url) = Url::parse(value)
                && matches!(url.scheme(), "http" | "https")
                && url.username().is_empty()
                && url.password().is_none()
                && !value.contains('\\')
                && !value.contains(char::is_control)
            {
                row.insert("URL".into(), value.into());
            } else {
                warn("Unsafe or invalid URL");
            }
        }
    }
}

const NAMES: &[(&str, &str)] = &[
    ("editor", "editor"),
    ("translator", "translator"),
    ("series-editor", "collection-editor"),
    ("interviewer", "interviewer"),
    ("director", "director"),
    ("performer", "performer"),
    ("producer", "producer"),
    ("composer", "composer"),
];

const DATES: &[(&str, &str, &str)] = &[
    ("access-date", "accessed", "Invalid access date"),
    ("conference-date", "event-date", "Invalid conference date"),
];

/// Whether a work-level source metadata field may affect the exported record.
/// Author-specific metadata is always private, irrespective of its name.
pub fn public_field(name: &str) -> bool {
    static SOURCES: LazyLock<HashSet<&str>> = LazyLock::new(|| {
        PUBLIC_FIELDS
            .iter()
            .flat_map(|(_, fields)| fields.iter().copied())
            .chain(NAMES.iter().map(|&(key, _)| key))
            .chain(DATES.iter().map(|&(key, _, _)| key))
            .chain(mapping::ISSUE_DATES)
            .chain(["language", "url"])
            .collect()
    });
    SOURCES.contains(name)
}

// Ordered alternatives per CSL variable. Unused alternatives are reported.
const PUBLIC_FIELDS: &[(&str, &[&str])] = &[
    ("title-short", &["short-title"]),
    (
        "container-title",
        &[
            "book-title",
            "proceedings-title",
            "website-title",
            "repository",
        ],
    ),
    ("container-title-short", &["journal-abbreviation"]),
    ("volume", &["volume"]),
    ("issue", &["issue"]),
    ("page", &["pages"]),
    ("page-first", &["start-page"]),
    ("part-number", &["part"]),
    ("supplement-number", &["supplement"]),
    ("chapter-number", &["chapter"]),
    ("section", &["section"]),
    ("collection-title", &["series"]),
    (
        "publisher",
        &["publisher", "university", "institution", "distributor"],
    ),
    ("publisher-place", &["place"]),
    ("edition", &["edition"]),
    ("version", &["version"]),
    (
        "number",
        &[
            "article-number",
            "report-number",
            "document-number",
            "publication-number",
            "standard-number",
            "bill-number",
            "statute-number",
            "docket-number",
            "episode-number",
        ],
    ),
    ("event-title", &["conference-name"]),
    ("event-place", &["conference-location"]),
    ("genre", &["degree", "manuscript-type", "presentation-type"]),
    ("status", &["publication-status"]),
    ("medium", &["medium"]),
    ("jurisdiction", &["jurisdiction"]),
    ("authority", &["court", "legislative-body"]),
    ("ISSN", &["issn"]),
    ("ISBN", &["isbn"]),
    ("PMCID", &["pmcid"]),
];

pub(super) fn convert(work: &Reference, warnings: &mut Vec<Warning>, csl: bool) -> Row {
    let mut warn = |message: &str| {
        warnings.push(Warning {
            id: work.id,
            message: message.into(),
        })
    };
    let b = &work.bibliography;
    let mut row = Row::new();
    row.insert("id".into(), work.citation_key.as_str().into());
    if csl {
        row.insert("type".into(), kind(b.kind, &mut warn).into());
    }
    row.insert("title".into(), b.title.as_str().into());
    if b.authors.is_empty() {
        warn("Missing author");
    } else {
        row.insert(
            "author".into(),
            Value::Array(b.authors.iter().map(author).collect()),
        );
    }
    identifiers(b, &mut row, &mut warn);
    let mut fields = Metadata::new(b);
    fields.names(&mut row);
    fields.dates(b, &mut row, &mut warn);
    fields.fields(b, &mut row, &mut warn);
    fields.report(&mut warn);
    row
}
