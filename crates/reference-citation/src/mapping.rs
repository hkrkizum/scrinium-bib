//! Translate selected records to native Hayagriva entries. Only named public
//! fields participate; unknown and author-specific metadata stay in the library.
mod dates;
mod kinds;

use hayagriva::{
    Entry,
    types::{
        EntryType as T, FormatString, MaybeTyped, Person, PersonRole, PersonsWithRoles, Publisher,
        QualifiedUrl,
    },
};
use reference_domain::{Author, Bibliography, Reference, ReferenceKind as K};
use std::str::FromStr;

pub use self::kinds::{Mapping, classification};
use crate::{Error, Result, Warning};

struct Fields<'a>(&'a Bibliography);

fn nonempty(value: &str) -> Option<&str> {
    let text = value.trim();
    (!text.is_empty()).then_some(text)
}

impl<'a> Fields<'a> {
    fn values(&self, key: &str) -> impl Iterator<Item = &'a str> {
        self.0
            .metadata
            .iter()
            .filter(move |f| f.author.is_none() && f.name == key)
            .filter_map(|f| nonempty(&f.value))
    }

    fn first(&self, key: &str) -> Option<&'a str> {
        self.values(key).next()
    }

    fn container(&self, kind: T, warn: &mut impl FnMut(&str)) -> Option<FormatString> {
        let mut short = None;
        if kind == T::Periodical {
            let mut candidates = self.values("journal-abbreviation");
            short = candidates.next();
            if short.is_none() {
                warn("Missing journal abbreviation");
            } else if candidates.any(|v| Some(v) != short) {
                warn("Ambiguous journal abbreviation");
            }
        }
        let fallback = match kind {
            T::Book => self.first("book-title"),
            T::Proceedings => self.first("proceedings-title"),
            T::Web | T::Thread | T::Blog => self.first("website-title"),
            T::Repository => self.first("repository"),
            _ => None,
        };
        let long = self
            .0
            .container_title
            .as_deref()
            .and_then(nonempty)
            .or(fallback);
        if long.is_none()
            && matches!(
                kind,
                T::Periodical | T::Book | T::Proceedings | T::Newspaper
            )
        {
            warn("Missing container");
        }
        long.or(short).map(|value| title(value, short))
    }
}

fn title(long: &str, short: Option<&str>) -> FormatString {
    match short {
        Some(short) => FormatString::with_short(long, short),
        None => FormatString::with_value(long),
    }
}

fn person(name: &str, given: Option<&str>) -> Person {
    Person {
        name: name.into(),
        given_name: given.map(str::to_owned),
        prefix: None,
        suffix: None,
        comma_suffix: false,
        alias: None,
    }
}

// Editors and translators are stored as repeated strings. Only split when a
// separator was supplied, preserving unsplit organizational and CJK names.
fn contributor(text: &str) -> Person {
    if let Some(group) = text.strip_suffix(',') {
        return person(group.trim_end(), None);
    }
    if text.contains(',')
        && let Ok(name) = text.parse::<Person>()
    {
        return name;
    }
    person(text, None)
}

fn typed<T: FromStr>(value: &str) -> MaybeTyped<T> {
    value
        .parse()
        .map(MaybeTyped::Typed)
        .unwrap_or_else(|_| MaybeTyped::String(value.to_owned()))
}

/// Extract a DOI from a resolver URL or a prefixed identifier.
pub(crate) fn bare_doi(value: &str) -> &str {
    [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
        "doi:",
    ]
    .iter()
    .find_map(|prefix| {
        value
            .get(..prefix.len())
            .filter(|s| s.eq_ignore_ascii_case(prefix))
            .map(|_| value[prefix.len()..].trim())
    })
    .unwrap_or(value)
}

// Export a single public link. Prefer a publisher link over a redundant
// resolver. Do not allow an old resolver to override a corrected DOI in
// styles that print the URL instead of the DOI.
pub(crate) fn public_url<'a>(
    work: &'a Bibliography,
    warn: &mut impl FnMut(&str),
) -> Option<&'a str> {
    let doi = work.doi.as_deref().and_then(nonempty).map(bare_doi);
    let mut publisher = None;
    let mut resolver = None;
    let mut invalid = false;
    let mut confidential = false;
    let mut conflict = false;
    for value in Fields(work).values("url") {
        if reference_domain::public_link::has_credentials(value) {
            confidential = true;
            continue;
        }
        let Ok(url) = url::Url::parse(value) else {
            invalid = true;
            continue;
        };
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || value.contains('\\')
            || value.contains(char::is_control)
        {
            invalid = true;
            continue;
        }
        match url.host_str().map(|host| host.trim_end_matches('.')) {
            Some("doi.org" | "dx.doi.org") => {
                if doi
                    .is_some_and(|id| !url.path().trim_start_matches('/').eq_ignore_ascii_case(id))
                {
                    conflict = true;
                } else {
                    resolver.get_or_insert(value);
                }
            }
            _ => {
                publisher.get_or_insert(value);
            }
        }
    }
    if confidential {
        warn("Private URL omitted");
    }
    if invalid {
        warn("Unsafe or invalid URL");
    }
    if conflict {
        warn("Conflicting DOI URL");
    }
    publisher.or(resolver)
}

/// Choose the most precise reliable publication date and identify its source.
/// An absent key denotes the publication year on the work itself.
pub(crate) fn publication_date(
    work: &Bibliography,
    warn: &mut impl FnMut(&str),
) -> Option<(hayagriva::types::Date, Option<&'static str>)> {
    dates::issued(&Fields(work), warn)
}

pub(crate) use self::dates::{ISSUE_DATES, parse as parse_date};

fn publication(item: &mut Entry, fields: &Fields<'_>, warn: &mut impl FnMut(&str)) {
    let work = fields.0;
    let publisher = fields.first("publisher").or_else(|| match work.kind {
        K::Thesis => fields.first("university"),
        K::Report | K::GovernmentDocument | K::Standard | K::WorkingPaper => {
            fields.first("institution")
        }
        _ => None,
    });
    let place = fields.first("place");
    if publisher.is_some() || place.is_some() {
        item.set_publisher(Publisher::new(
            publisher.map(FormatString::with_value),
            place.map(FormatString::with_value),
        ));
    }
    if let Some(value) = fields.first("degree") {
        item.set_genre(FormatString::with_value(value));
    }
    if let Some(value) = fields.first("volume") {
        item.set_volume(typed(value));
    }
    if let Some(value) = fields.first("issue") {
        item.set_issue(typed(value));
    }
    if let Some(value) = fields.first("edition") {
        item.set_edition(typed(value));
    }
    if let Some(value) = fields.first("chapter") {
        item.set_chapter(typed(value));
    }
    if let Some(value) = fields.first("pages").or_else(|| fields.first("start-page")) {
        item.set_page_range(typed(value));
    }
    if let Some(value) = fields
        .first("article-number")
        .or_else(|| fields.first("report-number"))
        .or_else(|| fields.first("document-number"))
    {
        item.set_keyed_serial_number("serial", value.to_owned());
    }
    if let Some(value) = fields.first("isbn") {
        item.set_isbn(value.into());
    }
    if let Some(value) = fields.first("issn") {
        item.set_issn(value.into());
    }
    if let Some(value) = fields.first("pmcid") {
        item.set_pmcid(value.into());
    }
    if let Some(value) = work.pmid.as_deref().and_then(nonempty) {
        item.set_pmid(value.into());
    }
    if let Some(value) = work.doi.as_deref().and_then(nonempty) {
        if reference_domain::public_link::has_credentials(value) {
            warn("Private URL omitted");
        } else {
            item.set_doi(bare_doi(value).into());
        }
    }
    if let Some(value) = fields.first("language") {
        let language = match value {
            "eng" => "en",
            "jpn" => "ja",
            _ => value,
        };
        if let Ok(language) = language.parse() {
            item.set_language(language);
        }
    }
    if let Some(value) = public_url(work, warn) {
        if let Ok(mut url) = value.parse::<QualifiedUrl>() {
            if let Some(raw) = fields.first("access-date") {
                url.visit_date = dates::parse(raw);
                if url.visit_date.is_none() {
                    warn("Invalid access date");
                }
            }
            item.set_url(url);
        } else {
            warn("Unsafe or invalid URL");
        }
    }
}

/// Build one public record for the formatting session. The internal ID links
/// citation occurrences; the permanent manuscript key is never rewritten.
pub fn entry(reference: &Reference, warnings: &mut Vec<Warning>) -> Result<Entry> {
    let work = &reference.bibliography;
    let fields = Fields(work);
    let key = reference.id.0.to_string();
    let mut warn = |text: &str| {
        warnings.push(Warning {
            id: reference.id,
            message: text.into(),
        })
    };
    let (mapping, kind, parent) = kinds::shape(work.kind);
    match mapping {
        Mapping::Approximate(target) => warn(&format!("Approximate type: {target}")),
        Mapping::Unsupported => warn("Unsupported type"),
        Mapping::Direct(_) => {}
    }
    if work.title.trim().is_empty() {
        return Err(Error::Invalid("Missing title".into()));
    }
    let mut item = Entry::new(&key, kind);
    item.set_title(title(&work.title, fields.first("short-title")));
    if work.authors.is_empty() {
        warn("Missing author");
    } else {
        item.set_authors(
            work.authors
                .iter()
                .map(|a| match a {
                    Author::Person { family, given } => person(family, Some(given)),
                    Author::Organization(name) => person(name, None),
                })
                .collect(),
        );
    }
    let editors: Vec<_> = fields.values("editor").map(contributor).collect();
    if !editors.is_empty() {
        item.set_editors(editors);
    }
    let translators: Vec<_> = fields.values("translator").map(contributor).collect();
    if !translators.is_empty() {
        item.set_affiliated(vec![PersonsWithRoles::new(
            translators,
            PersonRole::Translator,
        )]);
    }
    if let Some((date, _)) = publication_date(work, &mut warn) {
        item.set_date(date);
    } else {
        warn("Missing year");
    }
    publication(&mut item, &fields, &mut warn);
    let mut parents = Vec::new();
    if let Some(parent_kind) = parent {
        let mut container = Entry::new(&key, parent_kind);
        if let Some(title) = fields.container(parent_kind, &mut warn) {
            container.set_title(title);
        }
        parents.push(container);
    }
    if matches!(work.kind, K::ConferencePaper | K::ConferenceProceeding) {
        let mut event = Entry::new(&key, T::Conference);
        if let Some(name) = fields.first("conference-name") {
            event.set_title(FormatString::with_value(name));
        }
        if let Some(place) = fields.first("conference-location") {
            event.set_location(FormatString::with_value(place));
        }
        // Hayagriva otherwise treats a parent's date as the publication date.
        if let Some(raw) = fields.first("conference-date")
            && item.date().is_some()
        {
            if let Some(date) = dates::parse(raw) {
                event.set_date(date);
            } else {
                warn("Invalid conference date");
            }
        }
        parents.push(event);
    }
    item.set_parents(parents);
    Ok(item)
}
