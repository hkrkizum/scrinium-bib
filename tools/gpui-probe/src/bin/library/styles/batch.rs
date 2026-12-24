//! Build a complete output batch without navigating the library.
mod identity;
#[cfg(test)]
mod tests;
mod view;
pub(super) use self::identity::{rebind, targets};

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use gpui::{App, Context, Entity, WeakEntity, Window, prelude::*, px};
use gpui_kit::component::{
    WindowExt as _,
    menu::{PopupMenu, PopupMenuItem},
};
use reference_domain::{Label, LabelKind};

use super::{LibraryView, ReferenceId, SqliteStore};
use crate::{
    config,
    saved_views::{Filters, Origin, SavedView},
    worker::{Query, Scope, SearchField},
};

const LIMIT: u32 = 1_000;

pub(super) fn text(key: &'static str) -> &'static str {
    static TEXT: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
        include_str!("batch/ja.tsv")
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .collect()
    });
    TEXT.get(key).copied().unwrap_or(key)
}

#[derive(Clone)]
pub(super) enum Target {
    Collection(Label),
    Saved(String, String, Option<String>),
    View(String, SavedView, Option<String>),
}

// The originating query is independent of later selections in the main window.
#[derive(Clone)]
pub(super) struct Source {
    target: Target,
    query: Query,
    scope: Option<Label>,
}

impl Source {
    pub(super) fn name(&self) -> &str {
        self.target.name()
    }

    /// Record source identity independently of the current library selection.
    pub(super) fn origin(&self) -> Option<Origin> {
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

    pub(super) fn load(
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
pub(super) fn live_ids(path: &Path, origin: &Origin) -> Result<Vec<ReferenceId>, &'static str> {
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
    pub(super) fn name(&self) -> &str {
        match self {
            Self::Collection(label) => &label.name,
            Self::Saved(name, ..) | Self::View(name, ..) => name,
        }
    }

    fn read(
        &self,
        path: &Path,
        applied: &Query,
        scope: Option<&Label>,
        limit: u32,
    ) -> Result<Vec<ReferenceId>, &'static str> {
        if applied.scope == Scope::Trash {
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

#[derive(Clone, Copy)]
enum Section {
    Collections,
    Searches,
    Views,
}

struct Picker {
    owner: WeakEntity<LibraryView>,
    db: PathBuf,
    query: Query,
    scope: Option<Label>,
    groups: Vec<Target>,
    searches: Vec<Target>,
    views: Vec<Target>,
    saved_status: Option<&'static str>,
    busy: bool,
    failure: Option<&'static str>,
}

impl Picker {
    fn targets(&self, section: Section) -> &[Target] {
        match section {
            Section::Collections => &self.groups,
            Section::Searches => &self.searches,
            Section::Views => &self.views,
        }
    }

    fn load_searches(&mut self, cx: &mut Context<Self>) {
        let path = self.db.clone();
        let settings =
            cx.background_spawn(async move { config::library(&path).map(|cfg| targets(&cfg)) });
        cx.spawn(async move |view, cx| {
            let entries = settings.await;
            // Closing this dialog discards any pending read.
            let _ = view.update(cx, |this, cx| {
                this.saved_status = match entries {
                    Ok((searches, views)) => {
                        this.searches = searches;
                        this.views = views;
                        None
                    }
                    Err(_) => Some("batch-settings"),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn choose(
        &mut self,
        section: Section,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let Some(target) = self.targets(section).get(index).cloned() else {
            return;
        };
        self.busy = true;
        self.failure = None;
        cx.notify();
        let db = self.db.clone();
        let mut source = Source {
            target,
            query: self.query.clone(),
            scope: self.scope.clone(),
        };
        let task = cx.background_spawn(async move {
            let ids = source
                .target
                .read(&db, &source.query, source.scope.as_ref(), LIMIT)?;
            source.target.bind(&db)?;
            Ok((ids, source))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            // Never open a new window after cancellation or a library switch.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Err(key) => this.failure = Some(key),
                    Ok((ids, source)) => {
                        let opened = this.owner.update(cx, |main, cx| {
                            if !window.has_active_dialog(cx)
                                || !main.can_batch()
                                || main.database != this.db
                                || main.query.generation != this.query.generation
                            {
                                return false;
                            }
                            window.close_dialog(cx);
                            main.open_batch(ids, source, window, cx);
                            true
                        });
                        if !matches!(opened, Ok(true)) {
                            this.failure = Some("batch-changed");
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl LibraryView {
    fn can_batch(&self) -> bool {
        self.results.ready && !self.in_trash() && !self.unavailable && !self.style_session.opening
    }

    pub(super) fn batch_menu(&self, menu: PopupMenu, view: &Entity<Self>, _: &App) -> PopupMenu {
        if !self.can_batch() {
            return menu;
        }
        let view = view.clone();
        menu.separator()
            .item(
                PopupMenuItem::new(text("batch-open")).on_click(move |_, window, cx| {
                    view.update(cx, |this, cx| this.batch_dialog(window, cx));
                }),
            )
    }

    fn batch_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) || !self.can_batch() {
            return;
        }
        let labels = &self.classification.labels;
        let active = labels
            .iter()
            .find(|l| self.query.scope == Scope::Label(l.id))
            .cloned();
        let owner = cx.weak_entity();
        let picker = cx.new(|cx| {
            let mut picker = Picker {
                owner,
                db: self.database.clone(),
                query: self.query.clone(),
                scope: active,
                groups: labels
                    .iter()
                    .filter(|l| l.kind == LabelKind::Collection)
                    .cloned()
                    .map(Target::Collection)
                    .collect(),
                searches: Vec::new(),
                views: Vec::new(),
                saved_status: Some("batch-loading"),
                busy: false,
                failure: None,
            };
            picker.load_searches(cx);
            picker
        });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title(text("batch-title"))
                .centered()
                .w(px(820.))
                .child(picker.clone())
        });
    }
}
