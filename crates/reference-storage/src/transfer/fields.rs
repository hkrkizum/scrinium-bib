//! Projection shared by the read-only preview and the confirmed write.
use super::{CONFLICT, PreviewRow, Result};
use reference_domain::{Author, Bibliography, ReferenceKind};
use std::collections::{BTreeMap, BTreeSet};

/// One selectable field. Metadata indices refer to the unchanged incoming row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    /// Reference type.
    Kind,
    /// Publication title.
    Title,
    /// Complete ordered author list, preserving links to existing authors.
    Authors,
    /// Publication year.
    Year,
    /// Journal or containing work.
    Container,
    /// Digital object identifier.
    Doi,
    /// PubMed identifier.
    Pmid,
    /// Abstract.
    Abstract,
    /// One ordered metadata occurrence.
    Metadata(usize),
}

/// Effect of taking an incoming field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// A missing local value can be supplied.
    Fill,
    /// A nonempty scalar would change.
    Replace,
    /// Append a distinct repeat or note without erasing local values.
    Append,
}

/// One field that can safely be chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    /// Source of the value.
    pub field: Field,
    /// Projected effect on the destination.
    pub effect: Effect,
}

/// The fields approved for one record.
pub type Selection = BTreeSet<Field>;
/// Explicit selections, keyed by zero-based preview row.
pub type Selections = BTreeMap<usize, Selection>;

struct Projection {
    choices: Vec<Choice>,
    result: Bibliography,
}

fn corresponding(from: &[Author], to: &[Author], i: usize) -> Option<usize> {
    let author = from.get(i)?;
    // Name equality alone cannot disambiguate two authors with the same name.
    if from.iter().filter(|a| *a == author).count() != 1 {
        return None;
    }
    let mut positions = to.iter().enumerate().filter(|(_, a)| *a == author);
    let (index, _) = positions.next()?;
    positions.next().is_none().then_some(index)
}

// Only known singletons can replace values. Unknown fields, private notes,
// author details and repeated values are always additive.
fn singleton(name: &str) -> bool {
    matches!(
        name,
        "volume"
            | "issue"
            | "pages"
            | "part"
            | "supplement"
            | "article-number"
            | "start-page"
            | "end-page"
            | "journal-abbreviation"
            | "publisher"
            | "edition"
            | "chapter"
            | "short-title"
            | "publication-date"
            | "print-date"
            | "epub-date"
    )
}

fn project(old: &Bibliography, new: &Bibliography, selected: Option<&Selection>) -> Projection {
    let mut result = old.clone();
    let mut choices = Vec::new();
    let mut take = |field, effect| {
        choices.push(Choice { field, effect });
        selected.map_or(effect == Effect::Fill, |fields| fields.contains(&field))
    };
    let effect = |blank| if blank { Effect::Fill } else { Effect::Replace };
    if new.kind != old.kind
        && new.kind != ReferenceKind::Other
        && take(Field::Kind, effect(old.kind == ReferenceKind::Other))
    {
        result.kind = new.kind;
    }
    if !new.title.trim().is_empty()
        && new.title != old.title
        && take(Field::Title, effect(old.title.trim().is_empty()))
    {
        result.title.clone_from(&new.title);
    }
    if let Some(year) = new.year
        && new.year != old.year
        && take(Field::Year, effect(old.year.is_none()))
    {
        result.year = Some(year);
    }
    for (field, local, source) in [
        (
            Field::Container,
            &mut result.container_title,
            &new.container_title,
        ),
        (Field::Doi, &mut result.doi, &new.doi),
        (Field::Pmid, &mut result.pmid, &new.pmid),
        (
            Field::Abstract,
            &mut result.abstract_text,
            &new.abstract_text,
        ),
    ] {
        if source.as_ref().is_some_and(|v| !v.trim().is_empty())
            && source != local
            && take(
                field,
                effect(local.as_ref().is_none_or(|v| v.trim().is_empty())),
            )
        {
            local.clone_from(source);
        }
    }
    let adopt_authors = !new.authors.is_empty()
        && new.authors != old.authors
        && old
            .metadata
            .iter()
            .filter_map(|m| m.author)
            .all(|i| corresponding(&old.authors, &new.authors, i).is_some())
        && take(Field::Authors, effect(old.authors.is_empty()));
    if adopt_authors {
        for metadata in &mut result.metadata {
            if let Some(i) = metadata.author {
                metadata.author = corresponding(&old.authors, &new.authors, i);
            }
        }
        result.authors.clone_from(&new.authors);
    }
    // Build slots against the original destination so choosing one repeat
    // does not change the meaning of other checkboxes.
    let mut slots = BTreeMap::new();
    for (i, m) in result.metadata.iter().enumerate() {
        slots
            .entry((m.name.as_str(), m.author))
            .or_insert_with(Vec::new)
            .push(i);
    }
    let mut counts = BTreeMap::new();
    for m in &new.metadata {
        *counts.entry((m.name.as_str(), m.author)).or_insert(0usize) += 1;
    }
    let mut occurrences = BTreeMap::new();
    let mut accepted = Vec::new();
    for (index, m) in new.metadata.iter().enumerate() {
        let name = m.name.as_str();
        if m.value.trim().is_empty()
            || matches!(
                name,
                "source-type"
                    | "source-type-code"
                    | "record-number"
                    | "source-library"
                    | "library-id"
                    | "doi"
                    | "pmid"
            )
        {
            continue;
        }
        let author = if let Some(i) = m.author {
            let mapped = if adopt_authors {
                // Positions belong to the exact ordered list taken from this source.
                new.authors.get(i).map(|_| i)
            } else {
                corresponding(&new.authors, &result.authors, i)
            };
            let Some(position) = mapped else {
                continue;
            };
            Some(position)
        } else {
            None
        };
        let existing = slots.get(&(name, author)).map_or(&[][..], Vec::as_slice);
        let count = occurrences
            .entry((name, author, &m.value))
            .or_insert(0usize);
        *count += 1;
        if existing
            .iter()
            .filter(|&&slot| result.metadata[slot].value == m.value)
            .count()
            >= *count
        {
            continue;
        }
        let replace =
            singleton(name) && existing.len() == 1 && counts.get(&(name, m.author)) == Some(&1);
        let blank = existing
            .iter()
            .all(|&slot| result.metadata[slot].value.trim().is_empty());
        let mode = if matches!(name, "notes" | "research-notes" | "legal-note") {
            Effect::Append
        } else if blank {
            Effect::Fill
        } else if replace {
            Effect::Replace
        } else {
            Effect::Append
        };
        if take(Field::Metadata(index), mode) {
            let mut value = m.clone();
            value.author = author;
            accepted.push((existing.first().copied().filter(|_| replace), value));
        }
    }
    for (slot, value) in accepted {
        if let Some(i) = slot {
            result.metadata[i] = value;
        } else {
            result.metadata.push(value);
        }
    }
    Projection { choices, result }
}

/// Enrich a work without replacing a supplied value, a note or an author list.
/// Linked fields require a unique corresponding author in the destination.
pub fn fill_missing(current: &Bibliography, incoming: &Bibliography) -> Bibliography {
    project(current, incoming, None).result
}

impl PreviewRow {
    fn project(&self, selected: Option<&Selection>) -> Option<Projection> {
        if !self.verified {
            return None;
        }
        let current = &self.existing.as_ref()?.bibliography;
        Some(project(current, &self.record.work, selected))
    }

    /// Options depend on whether the incoming author list has been chosen.
    pub fn changes(&self, selected: &Selection) -> Vec<Choice> {
        self.project(Some(selected))
            .map(|p| p.choices)
            .unwrap_or_default()
    }

    /// Propose non-destructive additions only, without committing anything.
    pub fn fill_blanks(&self) -> Selection {
        self.project(None)
            .into_iter()
            .flat_map(|p| p.choices)
            .filter(|choice| choice.effect == Effect::Fill)
            .map(|choice| choice.field)
            .collect()
    }

    /// Resolve the exact result, rejecting empty, unsupported or stale choices.
    pub fn reconciled(&self, selected: &Selection) -> Result<Bibliography> {
        let projected = self.project(Some(selected)).ok_or(CONFLICT)?;
        if selected.is_empty()
            || projected
                .choices
                .iter()
                .filter(|choice| selected.contains(&choice.field))
                .count()
                != selected.len()
        {
            return Err(CONFLICT);
        }
        Ok(projected.result)
    }
}
