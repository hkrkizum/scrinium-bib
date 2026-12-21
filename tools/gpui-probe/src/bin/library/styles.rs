//! One style window per library and one immutable rendering per output.
mod batch;
mod contract;
mod editing;
mod editor;
mod feed;
mod files;
mod journals;
mod launcher;
mod model;
mod recommend;
mod repository;
#[cfg(test)]
mod tests;
mod text;
mod view;

use gpui::{AnyWindowHandle, App, Context, WeakEntity, Window, prelude::*};
use gpui_kit::component::input::{InputEvent, InputState};
use reference_citation::{
    catalog::{Catalog, StyleInfo},
    output::Document,
};
use reference_domain::ReferenceId;
use reference_storage::SqliteStore;
use std::{path::PathBuf, time::Duration};

use self::{
    contract::{Action, Manager, Output},
    model::{document, filtered, format, reorder, samples},
    text::label,
};
use crate::{LibraryView, config, style_clipboard};

#[derive(Clone, PartialEq, Eq)]
struct Choice {
    title: String,
    id: String,
    revision: String,
    locale: String,
}

#[derive(Default)]
pub(super) struct Session {
    active: Option<(AnyWindowHandle, WeakEntity<Manager>)>,
    once: Option<Choice>,
    opening: bool,
    copying: bool,
}

impl Session {
    pub(super) fn closed(&mut self, id: gpui::WindowId) -> bool {
        if self
            .active
            .as_ref()
            .is_some_and(|(handle, _)| handle.window_id() == id)
        {
            self.active = None;
            return true;
        }
        false
    }
}

struct Runtime {
    main: AnyWindowHandle,
    batch: Option<String>,
    generation: u64,
    selection: model::Selection,
    revision: String,
}

fn catalog_dir() -> PathBuf {
    config::config_dir().join("styles")
}

fn copy(doc: Document, id: &str, sample: bool, warnings: bool, cx: &mut App) -> &'static str {
    let rich = style_clipboard::copy(doc.plain, doc.html, cx);
    if !sample && config::remember_style(id).is_err() {
        "styles-recent-error"
    } else if !rich && doc.lossy {
        "styles-plain"
    } else if warnings {
        "styles-warning"
    } else {
        "styles-copied"
    }
}

impl LibraryView {
    fn style_selection(&self) -> model::Selection {
        model::Selection::new(
            self.query.generation,
            &self.results.picks.ids,
            self.selected,
        )
    }
}

impl Manager {
    fn stale(&self, cx: &App) -> bool {
        !self.sample
            && self.owner.upgrade().is_none_or(|owner| {
                let main = owner.read(cx);
                !main.results.ready
                    || main.in_trash()
                    || !self.runtime.selection.matches(
                        main.query.generation,
                        &main.results.picks.ids,
                        main.selected,
                    )
            })
    }

    fn discard_stale(&mut self, cx: &App) -> bool {
        if self.plan.is_some() || !self.stale(cx) {
            return false;
        }
        self.status = label("styles-changed").into();
        self.preview = None;
        self.comparison = None;
        true
    }

    fn new(
        owner: WeakEntity<LibraryView>,
        main: AnyWindowHandle,
        db: PathBuf,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(label("style-search")));
        let locator = cx.new(|cx| InputState::new(window, cx));
        let title = cx.new(|cx| InputState::new(window, cx).placeholder(label("style-title")));
        cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        cx.subscribe(&locator, |this, input, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Change) || input.read(cx).is_composing() || this.busy {
                return;
            }
            let Some(page) = this.pages.get_mut(this.item) else {
                return;
            };
            let new = input.read(cx).value().to_string();
            if *page == new {
                return;
            }
            *page = new;
            this.preview = None;
            this.comparison = None;
            this.runtime.generation += 1;
            let request = this.runtime.generation;
            cx.spawn(async move |view, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                // Ignore a newer locator edit or a closed manager.
                let _ = view.update(cx, |this, cx| {
                    if request == this.runtime.generation && !this.busy {
                        this.refresh(cx)
                    }
                });
            })
            .detach();
            cx.notify();
        })
        .detach();
        Self {
            owner,
            db,
            search,
            locator,
            title,
            item: 0,
            works: vec![],
            pages: vec![],
            sample: true,
            sample_kind: None,
            catalog: None,
            selected: choice.id.clone(),
            pinned: None,
            default_id: choice.id,
            locale: choice.locale,
            favorites: vec![],
            recent: vec![],
            preview: None,
            comparison: None,
            busy: false,
            status: String::new(),
            editor: None,
            edit: None,
            plan: None,
            review: 0,
            filters: Default::default(),
            runtime: Runtime {
                main,
                batch: None,
                generation: 0,
                selection: model::Selection::default(),
                revision: choice.revision,
            },
        }
    }

    fn visible(&self, cx: &App) -> Vec<StyleInfo> {
        self.catalog
            .as_ref()
            .map(|catalog| {
                filtered(
                    catalog,
                    &self.filters,
                    &self.search.read(cx).value(),
                    &self.favorites,
                    &self.recent,
                )
            })
            .unwrap_or_default()
    }

    fn reload(
        &mut self,
        ids: Vec<ReferenceId>,
        selection: model::Selection,
        batch: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.plan.is_some() || self.editor.is_some() {
            return;
        }
        self.runtime.selection = selection;
        self.runtime.batch = batch;
        self.runtime.generation += 1;
        self.item = 0;
        self.pages.clear();
        self.works.clear();
        self.locator
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.sample = ids.is_empty();
        self.sample_kind = None;
        self.busy = true;
        self.preview = None;
        self.comparison = None;
        self.status.clear();
        let db = self.db.clone();
        let request = self.runtime.generation;
        let load = cx.background_spawn(async move {
            let works = if ids.is_empty() {
                samples(None).map_err(|_| "styles-pick")
            } else {
                SqliteStore::read_selection(&db, &ids).map_err(|_| "styles-pick")
            };
            let catalog = Catalog::open(catalog_dir());
            (
                works,
                catalog,
                config::app(),
                config::library(&db),
                config::recent_styles(),
            )
        });
        cx.spawn(async move |view, cx| {
            let (works, catalog, app, library, recent) = load.await;
            // No transfer to a newly opened window.
            let _ = view.update(cx, move |this, cx| {
                if request != this.runtime.generation {
                    return;
                }
                this.busy = false;
                cx.notify();
                let Ok(catalog) = catalog else {
                    this.status = label("styles-catalog").into();
                    return;
                };
                this.catalog = Some(catalog);
                this.recent = recent;
                if let (Ok(app), Ok(library)) = (app, library) {
                    this.favorites = app.style_favorites;
                    this.default_id = library.style_id;
                    this.runtime.revision = library.style_revision;
                } else {
                    this.status = label("styles-config").into();
                }
                if this.discard_stale(cx) {
                    return;
                }
                match works {
                    Err(key) => this.status = label(key).into(),
                    Ok(works) => {
                        this.pages = vec![String::new(); works.len()];
                        this.works = works;
                        this.refresh(cx);
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.runtime.generation += 1;
        let request = self.runtime.generation;
        self.preview = None;
        self.comparison = None;
        cx.notify();
        let Some(catalog) = self.catalog.clone() else {
            return;
        };
        if self.works.is_empty() {
            return;
        }
        let editing = self.editor.is_some();
        let plan = self.plan.clone();
        let review = self.review;
        let id = self.selected.clone();
        let pinned = self.pinned.clone();
        let locale = self.locale.clone();
        let mut works = self.works.clone();
        let pages = self.pages.clone();
        let revision = (id == self.default_id && !self.runtime.revision.is_empty())
            .then(|| self.runtime.revision.clone());
        self.busy = true;
        let job = cx.background_spawn(async move {
            let (current, other) = if let Some(plan) = plan {
                let change = plan.changes.get(review).ok_or_else(|| {
                    reference_citation::Error::Invalid("Missing candidate".into())
                })?;
                (
                    plan.resolve(&change.next.id)?,
                    if editing {
                        Some(id.clone())
                    } else {
                        change.previous.as_ref().map(|old| old.id.clone())
                    },
                )
            } else {
                (catalog.resolve(&id)?, pinned.filter(|p| *p != id))
            };
            let changed = revision.is_some_and(|r| r != current.revision && current.info.id == id);
            let notes = journals::apply(&mut works)?;
            let mut primary = format(&current.xml, &locale, &works, &pages)?;
            primary.warnings.extend(notes.clone());
            let extra = other.map(|other| {
                let style = catalog.resolve(&other)?;
                let mut result = format(&style.xml, &locale, &works, &pages)?;
                result.warnings.extend(notes);
                reference_citation::Result::Ok(result)
            });
            reference_citation::Result::Ok((primary, extra, changed))
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            // A closed manager has no destination for this output.
            let _ = view.update(cx, move |this, cx| {
                if request != this.runtime.generation {
                    return;
                }
                this.busy = false;
                cx.notify();
                if this.discard_stale(cx) {
                    return;
                }
                match result {
                    Ok((primary, other, changed)) => {
                        this.preview = Some(primary);
                        match other {
                            Some(Ok(output)) => this.comparison = Some(output),
                            Some(Err(_)) => this.status = label("styles-compare-failed").into(),
                            None => {}
                        }
                        if changed {
                            this.status = label("styles-missing").into();
                        }
                    }
                    Err(error) => this.status = format!("{} {error}", label("styles-preview")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose(&mut self, make_default: bool, cx: &mut Context<Self>) {
        let Some(Ok(style)) = self.catalog.as_ref().map(|c| c.resolve(&self.selected)) else {
            return;
        };
        let choice = Choice {
            title: style
                .info
                .title
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(2048)
                .collect::<String>()
                .trim_end()
                .to_owned(),
            id: self.selected.clone(),
            revision: style.revision,
            locale: self.locale.clone(),
        };
        if make_default {
            if config::set_default_style(
                &self.db,
                &choice.id,
                &choice.revision,
                &choice.locale,
                &choice.title,
            )
            .is_err()
            {
                self.status = label("styles-config").into();
                return;
            }
            self.default_id.clone_from(&choice.id);
            self.runtime.revision.clone_from(&choice.revision);
        }
        let result = self.owner.update(cx, |main, cx| {
            if make_default {
                let prefs = &mut main.prefs.library;
                prefs.style_id.clone_from(&choice.id);
                prefs.style_revision.clone_from(&choice.revision);
                prefs.style_locale.clone_from(&choice.locale);
                prefs.style_title.clone_from(&choice.title);
            }
            main.style_session.once = (!make_default).then_some(choice);
            cx.notify();
        });
        self.status = label(if result.is_err() {
            "styles-open"
        } else if make_default {
            "styles-updated"
        } else {
            "styles-once"
        })
        .into();
    }

    fn activate_item(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.pages.get(index) {
            self.item = index;
            self.locator
                .update(cx, |input, cx| input.set_value(page.clone(), window, cx));
        }
    }

    fn act(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.status.clear();
        cx.notify();
        match action {
            Action::Filter(f) => self.filters = f,
            Action::Reset => {
                self.filters = Default::default();
                self.search
                    .update(cx, |input, cx| input.set_value("", window, cx));
            }
            Action::Reload => {
                if let Some(owner) = self.owner.upgrade() {
                    let main = owner.read(cx);
                    if !main.results.ready || main.in_trash() {
                        self.status = label("styles-pick").into();
                        return;
                    }
                    self.reload(
                        main.results.picks.ids.clone(),
                        main.style_selection(),
                        None,
                        window,
                        cx,
                    );
                }
            }
            Action::Favorite(id) => {
                let add = !self.favorites.contains(&id);
                if config::set_style_favorite(&id, add).is_err() {
                    self.status = label("styles-config").into();
                } else if add {
                    self.favorites.push(id);
                } else {
                    self.favorites.retain(|i| i != &id);
                }
            }
            Action::Select(id) => {
                self.selected = id;
                self.refresh(cx);
            }
            Action::Review(i) => {
                self.review = i;
                self.refresh(cx);
            }
            Action::Pin => {
                self.pinned = if self.pinned.is_some() {
                    None
                } else {
                    Some(self.selected.clone())
                };
                self.refresh(cx);
            }
            Action::Locale(locale) => {
                self.locale = locale;
                self.refresh(cx);
            }
            Action::Sample(one) if self.sample => {
                if let Ok(records) = samples(one) {
                    self.works = records;
                    self.sample_kind = one;
                    self.pages = vec![String::new(); self.works.len()];
                    self.activate_item(0, window, cx);
                    self.refresh(cx);
                }
            }
            Action::Item(i) => self.activate_item(i, window, cx),
            Action::Move(from, to) => {
                if reorder(&mut self.works, &mut self.pages, from, to) {
                    self.activate_item(to, window, cx);
                    self.refresh(cx);
                }
            }
            Action::Open(i) if !self.sample => {
                let Some(work) = self.works.get(i) else {
                    return;
                };
                let id = work.id;
                let owner = self.owner.clone();
                let opened = self.runtime.main.update(cx, move |_, main, cx| {
                    owner
                        .update(cx, |this, cx| {
                            if this
                                .editing
                                .as_ref()
                                .is_some_and(|edit| edit.original.id != id)
                                || this.results.rank(id).is_none()
                                || this.in_trash()
                            {
                                return false;
                            }
                            main.activate_window();
                            this.begin_edit(id, main, cx);
                            true
                        })
                        .unwrap_or(false)
                });
                if !matches!(opened, Ok(true)) {
                    self.status = label("styles-edited").into();
                }
            }
            Action::Sample(_) | Action::Open(_) => {}
            Action::UseOnce | Action::Default if self.preview.is_some() => {
                self.choose(matches!(action, Action::Default), cx)
            }
            Action::UseOnce | Action::Default => {}
            Action::Copy(_) | Action::Rtf(_) | Action::Print(_) | Action::Save(..)
                if self.stale(cx) =>
            {
                self.status = label("styles-changed").into();
            }
            Action::Copy(which) => {
                if let Some(preview) = &self.preview
                    && let Ok(doc) = document(preview, which)
                {
                    self.status = label(copy(
                        doc,
                        &self.selected,
                        self.sample,
                        !preview.warnings.is_empty(),
                        cx,
                    ))
                    .into();
                    self.recent = config::recent_styles();
                }
            }
            Action::EditStyle => self.start_edit(window, cx),
            Action::Compare => self.compare(cx),
            Action::CommitEdit | Action::CancelEdit => {
                self.finish_edit(matches!(action, Action::CommitEdit), window, cx)
            }
            Action::Browse => self.open_repository(window, cx),
            Action::FindExample => self.open_example(window, cx),
            Action::Journals => self.open_journals(window, cx),
            Action::Repository => cx.open_url("https://www.zotero.org/styles"),
            Action::Import
            | Action::Confirm
            | Action::Cancel
            | Action::Duplicate
            | Action::Export
            | Action::Rollback
            | Action::Delete
            | Action::Rtf(_)
            | Action::Print(_)
            | Action::Save(_, _) => self.files(action, window, cx),
        }
    }
}
