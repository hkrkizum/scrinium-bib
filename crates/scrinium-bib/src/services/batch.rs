//! Resolve and verify complete selections independently of the active window.
mod identity;
#[cfg(test)]
mod tests;
mod views;

pub(crate) use self::identity::{rebind, targets};
use crate::{
    config,
    contracts::{Query, Scope, SearchField},
    policy::{Filters, Origin, SavedView},
};
use reference_domain::{Label, ReferenceId};
use reference_storage::SqliteStore;
use std::path::Path;

pub(crate) const LIMIT: u32 = 1_000;

#[derive(Clone)]
pub(crate) enum Target {
    Collection(Label),
    Saved(String, String, Option<String>),
    View(String, SavedView, Option<String>),
}

// The originating query is independent of later selections in the main window.
#[derive(Clone)]
pub(crate) struct Source {
    pub(crate) target: Target,
    pub(crate) query: Query,
    pub(crate) scope: Option<Label>,
}

impl Source {
    pub(crate) fn name(&self) -> &str {
        self.target.name()
    }

    /// Record source identity independently of the current library selection.
    pub(crate) fn origin(&self) -> Option<Origin> {
        let name = self.name().to_owned();
        Some(match &self.target {
            Target::Collection(label) => Origin::Collection {
                name,
                filters: collection_filters(&self.query, label).ok()?,
            },
            Target::Saved(_, _, id) => {
                let mut query = self.query.clone();
                query.field = SearchField::Advanced;
                query.term.clear();
                Origin::NamedSearch {
                    id: id.clone()?,
                    name,
                    filters: Filters::capture(&query, self.scope.as_ref()).ok()?,
                }
            }
            Target::View(_, _, id) => Origin::NamedView {
                name,
                id: id.clone()?,
            },
        })
    }

    pub(crate) fn load(
        &self,
        path: &Path,
        initial: &[ReferenceId],
    ) -> Result<Vec<reference_domain::Reference>, &'static str> {
        let ids = self
            .target
            .read(path, &self.query, self.scope.as_ref(), LIMIT)?;
        if !initial.is_empty() && initial != ids {
            return Err("batch-changed");
        }
        let loaded = SqliteStore::read_selection(path, &ids).map_err(|_| "batch-read")?;
        // A concurrent write or settings change must not silently substitute
        // a different membership between the index and bibliography reads.
        if self
            .target
            .read(path, &self.query, self.scope.as_ref(), LIMIT)?
            != ids
        {
            return Err("batch-changed");
        }
        Ok(loaded)
    }
}

fn collection_filters(applied: &Query, label: &Label) -> Result<Filters, &'static str> {
    let mut query = applied.clone();
    query.scope = Scope::Label(label.id);
    Filters::capture(&query, Some(label)).map_err(|_| "batch-invalid")
}

fn search_query(applied: &Query, expression: &str) -> Result<Query, &'static str> {
    if expression.trim().is_empty() || reference_storage::advanced::inspect(expression).is_err() {
        return Err("batch-invalid");
    }
    let mut query = applied.clone();
    query.field = SearchField::Advanced;
    expression.clone_into(&mut query.term);
    Ok(query)
}

fn read_ids(
    path: &Path,
    mut query: Query,
    expected: Option<&Label>,
    filters: Option<&Filters>,
    limit: u32,
) -> Result<Vec<ReferenceId>, &'static str> {
    let id = match query.scope {
        Scope::All => None,
        Scope::Label(id) => Some(id),
        Scope::Trash => return Err("batch-changed"),
    };
    query.limit = limit;
    query.offset = 0;
    let index = SqliteStore::read_batch_index(path, query.request(), id, query.pdf)
        .map_err(|_| "batch-read")?
        .ok_or("batch-limit")?;
    if expected.is_some_and(|label| !index.labels.contains(label))
        || filters.is_some_and(|filter| !filter.matches_scope(&index.labels))
    {
        return Err("batch-changed");
    }
    Ok(index.ids)
}

/// Re-evaluate the original scope and current named definition. An empty result
/// means all members left. A missing definition must not imply that outcome.
pub(crate) fn live_ids(path: &Path, origin: &Origin) -> Result<Vec<ReferenceId>, &'static str> {
    if !origin.valid() {
        return Err("batch-invalid");
    }
    let filters = match origin {
        Origin::Collection { filters, .. } => filters.clone(),
        Origin::Search { .. } | Origin::View(_) => return Err("batch-unbound"),
        Origin::NamedSearch { filters, .. } => {
            let cfg = config::library(path).map_err(|_| "batch-settings")?;
            let name = origin.current_name(&cfg).ok_or("batch-changed")?;
            let expression = cfg.searches.get(name).ok_or("batch-changed")?;
            let query = search_query(&filters.query(), expression)?;
            return read_ids(path, query, None, Some(filters), LIMIT);
        }
        Origin::NamedView { .. } => {
            let cfg = config::library(path).map_err(|_| "batch-settings")?;
            let name = origin.current_name(&cfg).ok_or("batch-changed")?;
            cfg.views.get(name).ok_or("batch-changed")?.filters.clone()
        }
    };
    if !filters.searchable() {
        return Err("batch-invalid");
    }
    read_ids(path, filters.query(), None, Some(&filters), LIMIT)
}

impl Target {
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Collection(label) => &label.name,
            Self::Saved(name, ..) | Self::View(name, ..) => name,
        }
    }

    pub(crate) fn read(
        &self,
        path: &Path,
        applied: &Query,
        scope: Option<&Label>,
        limit: u32,
    ) -> Result<Vec<ReferenceId>, &'static str> {
        if applied.in_trash() {
            return Err("batch-changed");
        }
        let ids = match self {
            Self::Collection(item) => {
                let filters = collection_filters(applied, item)?;
                read_ids(path, filters.query(), Some(item), None, limit)?
            }
            Self::Saved(_, expression, _) => {
                let settings = config::library(path).map_err(|_| "batch-settings")?;
                if !self.matches(&settings)
                    || applied.scope != scope.map_or(Scope::All, |item| Scope::Label(item.id))
                {
                    return Err("batch-changed");
                }
                read_ids(path, search_query(applied, expression)?, scope, None, limit)?
            }
            Self::View(_, definition, _) => {
                let settings = config::library(path).map_err(|_| "batch-settings")?;
                if !self.matches(&settings) {
                    return Err("batch-changed");
                }
                if !definition.filters.searchable() {
                    return Err("batch-invalid");
                }
                read_ids(
                    path,
                    definition.filters.query(),
                    None,
                    Some(&definition.filters),
                    limit,
                )?
            }
        };
        if ids.is_empty() {
            return Err("batch-empty");
        }
        Ok(ids)
    }
}
