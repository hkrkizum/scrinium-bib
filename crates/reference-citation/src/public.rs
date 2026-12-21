//! Public Zotero CSL catalog metadata, independent from the network transport.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

use serde::Deserialize;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{
    Error, Result,
    catalog::{Catalog, ImportPlan, MAX_BATCH, MAX_BATCH_BYTES, StyleInfo, inspect_xml},
};

const IDS: &str = "http://www.zotero.org/styles/";
const DOWNLOADS: &str = "https://www.zotero.org/styles/";

/// The only metadata URL for the style repository.
pub const INDEX_URL: &str = "https://www.zotero.org/styles-files/styles.json";
/// Cap the decompressed metadata response at this many bytes.
pub const MAX_INDEX_BYTES: usize = 8 * 1024 * 1024;
/// Cap each decompressed XML response at this many bytes.
pub const MAX_STYLE_BYTES: usize = crate::validation::MAX_BYTES;

/// One remote style summary, keyed by the canonical URI in its CSL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// CSL identifier, not a URL to fetch.
    pub id: String,
    /// Style or journal title.
    pub title: String,
    /// Optional abbreviated title.
    pub short: Option<String>,
    /// Citation category.
    pub format: String,
    /// Subject categories.
    pub fields: Vec<String>,
    /// Repository update timestamp in UTC.
    pub updated: String,
    /// Whether this style refers to an independent parent.
    pub dependent: bool,
}

impl Entry {
    fn searchable(&self) -> String {
        format!(
            "{} {} {} {} {}",
            self.title,
            self.short.as_deref().unwrap_or_default(),
            self.id,
            self.format,
            self.fields.join(" ")
        )
        .to_lowercase()
    }

    /// Match words in the title, short title, ID or subject categories.
    pub fn matches(&self, text: &str) -> bool {
        let data = self.searchable();
        text.to_lowercase()
            .split_whitespace()
            .all(|term| data.contains(term))
    }

    /// A later repository timestamp for the same CSL ID suggests an update.
    /// Only fetching and staging the XML can determine if its contents differ.
    pub fn newer_than(&self, info: &StyleInfo) -> bool {
        if info.id != self.id {
            return false;
        }
        let local = info
            .updated
            .as_ref()
            .and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok());
        matches!((timestamp(&self.updated),local),(Some(remote),Some(old)) if remote>old)
    }
}

// Zotero publishes UTC timestamps without the RFC3339 separator and suffix.
fn timestamp(raw: &str) -> Option<OffsetDateTime> {
    if raw.len() != 19 || raw.as_bytes().get(10) != Some(&b' ') {
        return None;
    }
    OffsetDateTime::parse(&format!("{}Z", raw.replace(' ', "T")), &Rfc3339).ok()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    name: String,
    title: String,
    title_short: Option<String>,
    href: String,
    dependent: u8,
    categories: Categories,
    updated: String,
}

#[derive(Deserialize)]
struct Categories {
    format: String,
    fields: Vec<String>,
}

fn index_error() -> Error {
    Error::Invalid("Invalid Zotero style index".into())
}

fn label(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 2048 && !value.chars().any(char::is_control)
}

fn category(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

impl Row {
    fn checked(self) -> Result<Entry> {
        let slug = &self.name;
        let allowed = slug.len() <= 256
            && slug
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            && slug
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !allowed
            || self.href != format!("{DOWNLOADS}{slug}")
            || self.dependent > 1
            || !label(&self.title)
            || self.title_short.as_deref().is_some_and(|s| !label(s))
            || timestamp(&self.updated).is_none()
            || !category(&self.categories.format)
            || self.categories.fields.len() > 64
            || !self.categories.fields.iter().all(|s| category(s))
        {
            return Err(index_error());
        }
        Ok(Entry {
            id: format!("{IDS}{slug}"),
            title: self.title,
            short: self.title_short,
            dependent: self.dependent == 1,
            updated: self.updated,
            format: self.categories.format,
            fields: self.categories.fields,
        })
    }
}

#[derive(Debug)]
struct Index {
    entries: Vec<Entry>,
    terms: Vec<String>,
    positions: HashMap<String, usize>,
}

/// A validated metadata snapshot. Clones share the index with background tasks.
#[derive(Debug, Clone)]
pub struct Repository(Arc<Index>);

impl Repository {
    /// Parse an entire bounded index before replacing a prior snapshot.
    pub fn parse(json: &[u8]) -> Result<Self> {
        if json.len() > MAX_INDEX_BYTES {
            return Err(index_error());
        }
        let rows: Vec<Row> = serde_json::from_slice(json).map_err(|_| index_error())?;
        if !(1..=32_000).contains(&rows.len()) {
            return Err(index_error());
        }
        let mut entries = Vec::with_capacity(rows.len());
        let mut positions = HashMap::with_capacity(rows.len());
        let mut terms = Vec::with_capacity(rows.len());
        for row in rows {
            let entry = row.checked()?;
            if positions.insert(entry.id.clone(), entries.len()).is_some() {
                return Err(index_error());
            }
            terms.push(entry.searchable());
            entries.push(entry);
        }
        Ok(Self(Arc::new(Index {
            entries,
            terms,
            positions,
        })))
    }

    /// All summaries in repository order.
    pub fn entries(&self) -> &[Entry] {
        &self.0.entries
    }

    /// Look up an exact canonical CSL ID.
    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.0
            .positions
            .get(id)
            .and_then(|&i| self.entries().get(i))
    }

    /// Search locally, reusing a normalized text index without sending the query.
    pub fn search(&self, text: &str) -> Vec<&Entry> {
        let lowered = text.to_lowercase();
        let words: Vec<_> = lowered.split_whitespace().collect();
        self.entries()
            .iter()
            .zip(&self.0.terms)
            .filter(|(_, data)| words.iter().all(|term| data.contains(*term)))
            .map(|(row, _)| row)
            .collect()
    }

    /// Stage selected styles and missing independent parents. The transport
    /// must enforce byte limits and refuse redirects. Never follow CSL links
    /// directly, and never update an installed parent unless it was selected.
    pub fn stage(
        &self,
        catalog: &Catalog,
        ids: &[String],
        mut fetch: impl FnMut(&str) -> Result<String>,
    ) -> Result<ImportPlan> {
        if !(1..=MAX_BATCH).contains(&ids.len()) {
            return Err(Error::Invalid("Select 1 to 128 styles".into()));
        }
        let mut requested = HashSet::new();
        let mut queue = VecDeque::new();
        for id in ids {
            let item = self
                .get(id)
                .ok_or_else(|| Error::Invalid("Unknown Zotero style".into()))?;
            if requested.insert(&item.id) {
                queue.push_back(item);
            }
        }
        let mut files = Vec::new();
        let mut bytes = 0;
        while let Some(item) = queue.pop_front() {
            let slug = item.id.strip_prefix(IDS).ok_or_else(index_error)?;
            let xml = fetch(&format!("{DOWNLOADS}{slug}"))?;
            bytes += xml.len();
            if xml.len() > MAX_STYLE_BYTES || bytes > MAX_BATCH_BYTES {
                return Err(Error::Invalid("CSL download limit exceeded".into()));
            }
            let actual = inspect_xml(&xml)?;
            if actual.id != item.id || actual.parent.is_some() != item.dependent {
                return Err(Error::Invalid(format!(
                    "Unexpected CSL response for {}",
                    item.id
                )));
            }
            if let Some(id) = actual.parent {
                let parent = self
                    .get(&id)
                    .filter(|entry| !entry.dependent)
                    .ok_or_else(|| {
                        Error::Invalid(format!("{} requires independent parent {id}", item.title))
                    })?;
                if catalog.get(&id).is_none() && requested.insert(&parent.id) {
                    if requested.len() > MAX_BATCH {
                        return Err(Error::Invalid("Too many required styles".into()));
                    }
                    queue.push_back(parent);
                }
            }
            files.push(xml);
        }
        catalog.stage_xml(&files)
    }
}
