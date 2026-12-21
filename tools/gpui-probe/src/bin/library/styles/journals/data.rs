//! A portable row contains only journal data, never a copy of the work.
use std::collections::{BTreeSet, HashMap, HashSet};

use reference_citation::Warning;
use reference_domain::{MetadataField, Reference, ReferenceKind};
use serde::{Deserialize, Serialize};

use super::{Result, label};

const SHORT: &str = "journal-abbreviation";
const INVALID: &str = "bad-row";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Variant {
    #[default]
    Stored,
    Nlm,
    Iso,
    Custom,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Dictionary {
    pub(super) variant: Variant,
    pub(super) entries: Vec<Entry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    pub(super) title: String,
    pub(super) issn: String,
    pub(super) aliases: String,
    pub(super) nlm: String,
    pub(super) iso: String,
    pub(super) custom: String,
}

fn periodical(work: &Reference) -> bool {
    matches!(
        work.bibliography.kind,
        ReferenceKind::JournalArticle
            | ReferenceKind::ElectronicArticle
            | ReferenceKind::MagazineArticle
    )
}

fn normalized(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn parts(text: &str) -> impl Iterator<Item = &str> {
    text.split('|')
        .map(str::trim)
        .filter(|item| !item.is_empty())
}

// NBIB uses "1234-567X (Electronic)" as well as bare ISSNs. Never extract a
// numeric substring from a different identifier or arbitrary free text.
fn issn(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let value = match trimmed.split_once(" (") {
        Some((prefix, suffix))
            if ["electronic)", "print)", "linking)"]
                .iter()
                .any(|s| s.eq_ignore_ascii_case(suffix)) =>
        {
            prefix.trim_end()
        }
        _ => trimmed,
    };
    let (start, end) = value.split_at_checked(4)?;
    let end = end.strip_prefix('-').unwrap_or(end);
    if !start.bytes().all(|b| b.is_ascii_digit())
        || end.len() != 4
        || !end
            .bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_digit() || (i == 3 && matches!(b, b'x' | b'X')))
    {
        return None;
    }
    Some(format!("{start}-{}", end.to_ascii_uppercase()))
}

fn values<'a>(work: &'a Reference, name: &'a str) -> impl Iterator<Item = &'a str> {
    work.bibliography
        .metadata
        .iter()
        .filter(move |f| f.author.is_none() && f.name == name)
        .map(|f| f.value.trim())
        .filter(|v| !v.is_empty())
}

fn serials(work: &Reference) -> impl Iterator<Item = String> + '_ {
    ["issn", "eissn", "issn-l"]
        .into_iter()
        .flat_map(|key| values(work, key))
        .flat_map(parts)
        .filter_map(issn)
}

type Identity = (String, BTreeSet<String>);

impl Entry {
    pub(super) fn from_work(work: &Reference) -> Option<Self> {
        if !periodical(work) {
            return None;
        }
        let numbers: BTreeSet<_> = serials(work).collect();
        let title = work
            .bibliography
            .container_title
            .as_deref()
            .unwrap_or_default()
            .trim();
        if title.is_empty() && numbers.is_empty() {
            return None;
        }
        let mut shorts = values(work, SHORT);
        let nlm = shorts
            .next()
            .filter(|s| shorts.all(|other| other == *s))
            .unwrap_or_default();
        Some(Self {
            title: title.into(),
            issn: numbers.into_iter().collect::<Vec<_>>().join(" | "),
            nlm: nlm.into(),
            ..Self::default()
        })
    }

    pub(super) fn columns(&self) -> [&str; 6] {
        [
            &self.title,
            &self.issn,
            &self.aliases,
            &self.nlm,
            &self.iso,
            &self.custom,
        ]
    }

    pub(super) fn from_columns([title, issn, aliases, nlm, iso, custom]: [String; 6]) -> Self {
        Self {
            title,
            issn,
            aliases,
            nlm,
            iso,
            custom,
        }
    }

    pub(super) fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || self
                .columns()
                .iter()
                .any(|v| v.to_lowercase().contains(query))
            || issn(query)
                .is_some_and(|needle| parts(&self.issn).filter_map(issn).any(|v| v == needle))
    }

    fn key(&self) -> Identity {
        (
            normalized(&self.title),
            parts(&self.issn).filter_map(issn).collect(),
        )
    }

    fn check(&self) -> Result<()> {
        if self.title.is_empty()
            || [self.nlm.as_str(), &self.iso, &self.custom]
                .iter()
                .all(|s| s.is_empty())
            || self
                .columns()
                .iter()
                .any(|v| v.len() > 2048 || v.trim() != *v || v.contains(char::is_control))
        {
            return Err(INVALID);
        }
        if !self.issn.is_empty() && self.issn.split('|').any(|v| issn(v).is_none()) {
            return Err("bad-issn");
        }
        Ok(())
    }
}

impl Dictionary {
    // Reuse the TSV identity so equivalent print/electronic sets cannot
    // create a duplicate, even if a file listed the numbers in reverse.
    pub(super) fn teach(&self, seed: Entry) -> (Option<usize>, Entry) {
        let key = seed.key();
        let Some(i) = self.entries.iter().position(|item| item.key() == key) else {
            return (None, seed);
        };
        let mut row = self.entries[i].clone();
        if row.nlm.is_empty() {
            row.nlm = seed.nlm;
        }
        (Some(i), row)
    }

    pub(super) fn check(&self) -> Result<()> {
        let mut keys = HashSet::new();
        for row in &self.entries {
            row.check()?;
            if !keys.insert(row.key()) {
                return Err("duplicate");
            }
        }
        Ok(())
    }

    pub(super) fn put(&mut self, index: Option<usize>, row: Entry) -> Result<()> {
        row.check()?;
        let key = row.key();
        if self
            .entries
            .iter()
            .enumerate()
            .any(|(i, item)| Some(i) != index && item.key() == key)
        {
            return Err("duplicate");
        }
        if let Some(i) = index {
            *self.entries.get_mut(i).ok_or("stale")? = row;
        } else {
            self.entries.push(row);
        }
        Ok(())
    }

    // Validate the complete incoming set before changing the dialog draft.
    pub(super) fn merge(&mut self, entries: Vec<Entry>) -> Result<usize> {
        let additions = Self {
            entries,
            variant: self.variant,
        };
        additions.check()?;
        let mut replaced = 0;
        let positions: HashMap<_, _> = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, row)| (row.key(), i))
            .collect();
        for row in additions.entries {
            if let Some(i) = positions.get(&row.key()) {
                if self.entries[*i] != row {
                    self.entries[*i] = row;
                    replaced += 1;
                }
            } else {
                self.entries.push(row);
            }
        }
        Ok(replaced)
    }

    pub(super) fn apply(&self, works: &mut [Reference]) -> Vec<Warning> {
        if self.entries.is_empty() {
            return vec![];
        }
        let index = Index::build(&self.entries);
        let mut warnings = Vec::new();
        for work in works.iter_mut().filter(|item| periodical(item)) {
            if let Err(key) = self.use_entry(&index, work) {
                warnings.push(Warning {
                    id: work.id,
                    message: label(key).into(),
                });
            }
        }
        warnings
    }

    fn use_entry(&self, index: &Index, work: &mut Reference) -> Result<()> {
        if self.variant == Variant::Stored && values(work, SHORT).next().is_some() {
            return Ok(());
        }
        let Some(i) = index.find(work, &self.entries)? else {
            return Ok(());
        };
        let row = &self.entries[i];
        let short = match self.variant {
            Variant::Stored | Variant::Nlm => &row.nlm,
            Variant::Iso => &row.iso,
            Variant::Custom => &row.custom,
        };
        if short.is_empty() {
            return Err("missing-variant");
        }
        let bib = &mut work.bibliography;
        if bib
            .container_title
            .as_ref()
            .is_none_or(|s| s.trim().is_empty())
        {
            bib.container_title = Some(row.title.clone());
        }
        bib.metadata
            .retain(|f| f.author.is_some() || f.name != SHORT);
        bib.metadata.push(MetadataField {
            name: SHORT.into(),
            value: short.clone(),
            author: None,
        });
        Ok(())
    }
}

#[derive(Default)]
struct Index {
    names: HashMap<String, HashSet<usize>>,
    numbers: HashMap<String, HashSet<usize>>,
}

impl Index {
    fn build(rows: &[Entry]) -> Self {
        let mut index = Self::default();
        for (i, row) in rows.iter().enumerate() {
            for name in std::iter::once(row.title.as_str()).chain(parts(&row.aliases)) {
                index.names.entry(normalized(name)).or_default().insert(i);
            }
            for id in parts(&row.issn).filter_map(issn) {
                index.numbers.entry(id).or_default().insert(i);
            }
        }
        index
    }

    fn find(&self, work: &Reference, entries: &[Entry]) -> Result<Option<usize>> {
        let names = work
            .bibliography
            .container_title
            .as_deref()
            .and_then(|name| self.names.get(&normalized(name)));
        let ids: HashSet<_> = serials(work)
            .filter_map(|id| self.numbers.get(&id))
            .flatten()
            .copied()
            .collect();
        if ids.len() > 1 {
            return Err("ambiguous");
        }
        if let Some(i) = ids.iter().next() {
            return if names.is_some_and(|rows| !rows.contains(i)) {
                Err("ambiguous")
            } else {
                Ok(Some(*i))
            };
        }
        match names {
            Some(rows) if rows.len() > 1 => Err("ambiguous"),
            Some(rows) => {
                let row = rows.iter().next().copied();
                // An unknown ISSN cannot identify a known, differently
                // numbered journal, even when the titles are identical.
                if row.is_some_and(|i| !entries[i].issn.is_empty())
                    && serials(work).next().is_some()
                {
                    return Err("ambiguous");
                }
                Ok(row)
            }
            None => Ok(None),
        }
    }
}
