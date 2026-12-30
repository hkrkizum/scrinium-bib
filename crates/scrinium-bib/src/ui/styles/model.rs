//! Shared query and rendering operations independent of GPUI.
use super::contract::{Filters, Output, Source};
pub(super) use crate::services::samples::samples;
use reference_citation::{
    Cite, Error, Rendered, Result,
    catalog::{Catalog, Resolved, StyleInfo},
    engine,
    output::Document,
};
use reference_domain::{Reference, ReferenceId};

pub(super) fn filtered(
    catalog: &Catalog,
    filters: &Filters,
    query: &str,
    favorites: &[String],
    recent: &[String],
) -> Vec<StyleInfo> {
    let mut styles: Vec<_> = catalog
        .styles()
        .iter()
        .filter(|style| {
            let source = match filters.source {
                Source::All => true,
                Source::Favorites => favorites.contains(&style.id),
                Source::Recent => recent.contains(&style.id),
                Source::Builtin => style.builtin,
                Source::Personal => !style.builtin,
            };
            source
                && style.matches(query)
                && filters
                    .format
                    .as_deref()
                    .is_none_or(|f| style.format.as_deref().unwrap_or_default() == f)
                && filters
                    .language
                    .as_deref()
                    .is_none_or(|l| style.locale.as_deref().unwrap_or_default() == l)
                && filters.subject.as_ref().is_none_or(|s| {
                    if s.is_empty() {
                        style.fields.is_empty()
                    } else {
                        style.fields.contains(s)
                    }
                })
        })
        .cloned()
        .collect();
    if filters.source == Source::Recent {
        styles.sort_by_key(|style| recent.iter().position(|id| id == &style.id));
    }
    styles
}

pub(super) fn pinned(catalog: &Catalog, id: &str, revision: &str) -> Result<Resolved> {
    let resolved = catalog.resolve(id)?;
    if !revision.is_empty() && resolved.revision != revision {
        return Err(Error::Invalid("Style revision changed".into()));
    }
    Ok(resolved)
}

pub(super) fn format(
    xml: &str,
    locale: &str,
    works: &[Reference],
    pages: &[String],
) -> Result<Rendered> {
    format_sites(xml, locale, works, pages, &Default::default())
}

pub(super) fn format_sites(
    xml: &str,
    locale: &str,
    works: &[Reference],
    pages: &[String],
    sites: &crate::ui::papers::Sites,
) -> Result<Rendered> {
    if !pages.is_empty() && pages.len() != works.len() {
        return Err(Error::Invalid("Missing locator rows".into()));
    }
    if !super::manuscript::valid_sites(works, sites) {
        return Err(Error::Invalid("Invalid citation site".into()));
    }
    let distinct = super::manuscript::distinct(works)
        .ok_or_else(|| Error::Invalid("Inconsistent reference versions".into()))?;
    let mut cluster = Vec::new();
    let mut groups = Vec::with_capacity(sites.len() + 1);
    for (i, work) in works.iter().enumerate() {
        if sites.contains(&i) {
            groups.push(std::mem::take(&mut cluster));
        }
        cluster.push(Cite {
            id: work.id,
            page: pages
                .get(i)
                .map(|p| p.trim())
                .filter(|p| !p.is_empty())
                .map(str::to_owned),
        });
    }
    groups.push(cluster);
    engine::render(xml, locale, &distinct, &groups)
}

pub(super) fn document(output: &Rendered, which: Output) -> Result<Document> {
    match which {
        Output::Citation => Document::new(&output.citations, false),
        Output::Bibliography => Document::new(&output.bibliography, output.hanging_indent),
    }
}

pub(super) fn reorder(
    works: &mut [Reference],
    pages: &mut [String],
    from: usize,
    to: usize,
) -> bool {
    if works.len() != pages.len() || from.max(to) >= works.len() || from == to {
        return false;
    }
    let range = from.min(to)..=from.max(to);
    if from < to {
        works[range.clone()].rotate_left(1);
        pages[range].rotate_left(1);
    } else {
        works[range.clone()].rotate_right(1);
        pages[range].rotate_right(1);
    }
    true
}

/// The original table order is independent of reordering inside the preview.
#[derive(Default, Clone)]
pub(super) struct Selection {
    generation: u64,
    ids: Vec<ReferenceId>,
    current: Option<ReferenceId>,
}

impl Selection {
    pub(super) fn new(generation: u64, ids: &[ReferenceId], current: Option<ReferenceId>) -> Self {
        Self {
            generation,
            ids: ids.to_vec(),
            current,
        }
    }

    pub(super) fn matches(
        &self,
        generation: u64,
        ids: &[ReferenceId],
        current: Option<ReferenceId>,
    ) -> bool {
        self.generation == generation && self.ids == ids && self.current == current
    }
}
