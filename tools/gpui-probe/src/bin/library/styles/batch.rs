//! Build a complete output batch without navigating the library.
#[cfg(test)]
mod tests;
mod view;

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
enum Target {
    Collection(Label),
    Saved(String, String),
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

impl Target {
    fn name(&self) -> &str {
        match self {
            Self::Collection(label) => &label.name,
            Self::Saved(name, _) => name,
        }
    }
    fn read(
        &self,
        path: &Path,
        applied: &Query,
        scope: Option<&Label>,
        limit: u32,
    ) -> Result<Vec<ReferenceId>, &'static str> {
        let mut query = applied.clone();
        if query.scope == Scope::Trash {
            return Err("batch-changed");
        }
        let label = match self {
            Self::Collection(item) => Some(item),
            Self::Saved(name, expression) => {
                let settings = config::library(path).map_err(|_| "batch-settings")?;
                if settings.searches.get(name) != Some(expression)
                    || query.scope != scope.map_or(Scope::All, |item| Scope::Label(item.id))
                {
                    return Err("batch-changed");
                }
                if expression.trim().is_empty()
                    || reference_storage::advanced::inspect(expression).is_err()
                {
                    return Err("batch-invalid");
                }
                query.field = SearchField::Advanced;
                query.term.clone_from(expression);
                scope
            }
        };
        query.limit = limit;
        query.offset = 0;
        let index = SqliteStore::read_batch_index(
            path,
            query.request(),
            label.map(|item| item.id),
            query.pdf,
        )
        .map_err(|_| "batch-read")?
        .ok_or("batch-limit")?;
        if label.is_some_and(|shown| !index.labels.contains(shown)) {
            return Err("batch-changed");
        }
        if index.ids.is_empty() {
            return Err("batch-empty");
        }
        Ok(index.ids)
    }
}

struct Picker {
    owner: WeakEntity<LibraryView>,
    db: PathBuf,
    query: Query,
    scope: Option<Label>,
    groups: Vec<Target>,
    searches: Vec<Target>,
    saved_status: &'static str,
    busy: bool,
    failure: Option<&'static str>,
}

impl Picker {
    fn targets(&self, saved: bool) -> &[Target] {
        if saved { &self.searches } else { &self.groups }
    }

    fn load_searches(&mut self, cx: &mut Context<Self>) {
        let path = self.db.clone();
        let settings = cx.background_spawn(async move {
            config::library(&path).map(|cfg| {
                cfg.searches
                    .into_iter()
                    .map(|(name, expr)| Target::Saved(name, expr))
                    .collect()
            })
        });
        cx.spawn(async move |view, cx| {
            let entries = settings.await;
            // Closing this dialog discards any pending read.
            let _ = view.update(cx, |this, cx| {
                this.saved_status = match entries {
                    Ok(items) => {
                        this.searches = items;
                        "batch-no-searches"
                    }
                    Err(_) => "batch-settings",
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn choose(&mut self, saved: bool, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(target) = self.targets(saved).get(index).cloned() else {
            return;
        };
        self.busy = true;
        self.failure = None;
        cx.notify();
        let source = Source {
            target: target.clone(),
            query: self.query.clone(),
            scope: self.scope.clone(),
        };
        let (db, query, scope) = (self.db.clone(), self.query.clone(), self.scope.clone());
        let task =
            cx.background_spawn(async move { target.read(&db, &query, scope.as_ref(), LIMIT) });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            // Never open a new window after cancellation or a library switch.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Err(key) => this.failure = Some(key),
                    Ok(ids) => {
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
                saved_status: "batch-loading",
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
                .w(px(672.))
                .child(picker.clone())
        });
    }
}
