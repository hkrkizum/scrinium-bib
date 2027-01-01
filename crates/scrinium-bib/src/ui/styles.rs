//! One style window per library and one immutable rendering per output.
mod batch;
mod contract;
mod detail;
mod editing;
mod editor;
mod feed;
mod files;
pub(crate) mod journals;
mod launcher;
mod manuscript;
mod model;
mod preflight;
mod quarto;
pub(crate) use self::quarto::suggest_path;
mod recommend;
mod repository;
#[cfg(test)]
mod tests;
pub(crate) mod text;
mod updates;
mod view;
mod writing;

#[cfg(test)]
use crate::services::operations::fixtures::SqliteStore;
use gpui::{AnyWindowHandle, App, Context, WeakEntity, Window, prelude::*};
use gpui_kit::component::{
    WindowExt as _,
    input::{InputEvent, InputState},
};
use reference_citation::{
    catalog::{Catalog, StyleInfo},
    output::Document,
};
use reference_domain::ReferenceId;
use std::{path::PathBuf, time::Duration};

use self::{
    contract::{Action, Manager, Output},
    model::{document, filtered, format, reorder, samples},
    text::label,
};
use crate::ui::{LibraryView, config, style_clipboard};

#[derive(Clone, PartialEq, Eq)]
struct Choice {
    title: String,
    id: String,
    revision: String,
    locale: String,
}

#[derive(Default)]
pub(super) struct Session {
    detail: detail::Detail,
    updates: Option<gpui::Task<()>>,
    active: Option<(AnyWindowHandle, WeakEntity<Manager>)>,
    once: Option<Choice>,
    opening: bool,
    pub(super) copying: bool,
}

impl Session {
    pub(super) fn closed(&mut self, id: gpui::WindowId) -> bool {
        if self
            .active
            .as_ref()
            .is_some_and(|(handle, _)| handle.window_id() == id)
        {
            // A pinned manager outlives its original window. Keep the weak handle.
            self.detail.invalidate();
            return true;
        }
        false
    }
}

struct Runtime {
    main: AnyWindowHandle,
    batch: Option<batch::Source>,
    paper: Option<writing::Active>,
    checkpoint: Option<writing::Checkpoint>,
    rendered_revision: String,
    loaded: bool,
    generation: u64,
    selection: model::Selection,
    revision: String,
}

pub(crate) fn catalog_dir() -> PathBuf {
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
            self.results.source_revision,
            self.results.picks.ids(),
            self.selected,
        )
    }
}

impl Action {
    fn available_for_source(&self, sample: bool, batch: bool) -> bool {
        match self {
            Self::Reload => !sample,
            Self::UseSelection | Self::AppendSelection => !batch,
            _ => true,
        }
    }

    fn blocked_by_locator(&self, composing: bool) -> bool {
        composing
            && matches!(
                self,
                Self::Reload
                    | Self::Papers
                    | Self::Quarto
                    | Self::UseSelection
                    | Self::AppendSelection
                    | Self::Open(_)
                    | Self::Item(_)
                    | Self::Move(_, _)
                    | Self::Site(_)
                    | Self::Sample(_)
            )
    }
}

fn reload_warning(busy: bool, editing: bool, composing: bool) -> Option<&'static str> {
    (busy || editing || composing).then(|| label("styles-reload-blocked"))
}

impl Manager {
    fn changed(&self, selection: &model::Selection, cx: &App) -> bool {
        self.owner.upgrade().is_none_or(|owner| {
            let main = owner.read(cx);
            main.database != self.db
                || !main.results.scope_ready()
                || main.query.in_trash()
                || !selection.matches(
                    main.results.source_revision,
                    main.results.picks.ids(),
                    main.selected,
                )
        })
    }

    fn stale(&self, cx: &App) -> bool {
        !self.runtime.loaded || (!self.sample && self.changed(&self.runtime.selection, cx))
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
        crate::ui::dismiss::on_escape(window, cx, |this, window, cx| {
            if this.editor.is_some() {
                this.act(Action::CancelEdit, window, cx);
            } else if this.plan.is_some() {
                this.act(Action::Cancel, window, cx);
            } else if this.allow_close(window, cx) {
                crate::ui::dock::close(window, cx);
            }
        });
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(label("style-search")));
        let locator = cx.new(|cx| InputState::new(window, cx));
        let title = cx.new(|cx| InputState::new(window, cx).placeholder(label("style-title")));
        cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.sidebar.catalog_scroll = Default::default();
            }
            cx.notify();
        })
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
            sites: Default::default(),
            list_mode: false,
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
            sidebar: Default::default(),
            runtime: Runtime {
                main,
                batch: None,
                paper: None,
                checkpoint: None,
                rendered_revision: String::new(),
                loaded: false,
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
        batch: Option<batch::Source>,
        intent: writing::Reload,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(warning) = reload_warning(
            self.busy,
            self.plan.is_some()
                || self.editor.is_some()
                // On the initial load GPUI Kit has not installed its root yet.
                || (self.runtime.generation > 0 && window.has_active_dialog(cx)),
            self.locator.read(cx).is_composing(),
        ) {
            self.status = warning.into();
            cx.notify();
            return;
        }
        if self.dirty() && intent.replaces(&self.works, &ids, batch.is_some()) {
            let owner = cx.weak_entity();
            self.protect(window, cx, move |window, cx, saved| {
                let intent = match (intent, saved) {
                    (writing::Reload::Reconcile, None) => writing::Reload::Discard,
                    (intent, _) => intent,
                };
                if let Some(owner) = owner.upgrade() {
                    owner.update(cx, |manager, cx| {
                        manager.reload_approved(ids, selection, batch, intent, window, cx);
                    });
                }
            });
            return;
        }
        self.reload_approved(ids, selection, batch, intent, window, cx);
    }

    fn reload_approved(
        &mut self,
        ids: Vec<ReferenceId>,
        selection: model::Selection,
        batch: Option<batch::Source>,
        intent: writing::Reload,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Retain the working copy after failed reads. It can still be recovered
        // by reloading, but cannot be rendered or published as current.
        self.runtime.loaded = false;
        self.runtime.generation += 1;
        let sample = !launcher::manuscript_requested(&ids, batch.is_some());
        let source = batch.clone();
        self.busy = true;
        self.preview = None;
        self.comparison = None;
        self.status.clear();
        let db = self.db.clone();
        let request = self.runtime.generation;
        let load = cx.background_spawn(async move {
            let works = if let Some(source) = source {
                source.load(&db, &ids).map_err(batch::text)
            } else if sample {
                samples(None).map_err(|_| label("styles-pick"))
            } else {
                crate::services::research::records(&db, &ids).map_err(|_| label("styles-pick"))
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
        cx.spawn_in(window, async move |view, cx| {
            let (works, catalog, app, library, recent) = load.await;
            // No transfer to a newly opened window.
            let _ = view.update_in(cx, move |this, window, cx| {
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
                if !sample && this.changed(&selection, cx) {
                    this.status = label("styles-changed").into();
                    return;
                }
                let keep = intent.retains_paper(sample, batch.is_some());
                let discard = this
                    .runtime
                    .checkpoint
                    .as_ref()
                    .filter(|_| matches!(intent, writing::Reload::Discard));
                let loaded = works.and_then(|fresh| {
                    if let Some(saved) = discard {
                        saved.reconcile(fresh)
                    } else if sample || this.sample || !keep {
                        manuscript::reconcile(&[], &[], 0, fresh)
                    } else {
                        manuscript::reconcile_sites(
                            &this.works,
                            &this.pages,
                            &this.sites,
                            this.item,
                            fresh,
                        )
                    }
                    .map_err(label)
                });
                let mut selected = match loaded {
                    Err(message) => {
                        this.status = message.into();
                        return;
                    }
                    Ok(rows) => rows,
                };
                if matches!(intent, writing::Reload::Append) {
                    selected.separate_additions();
                }
                if let Some(saved) = discard {
                    saved.restore_style(&mut this.selected, &mut this.locale);
                }
                this.runtime.loaded = true;
                this.runtime.selection = selection;
                if !keep {
                    this.runtime.paper = None;
                }
                this.runtime.batch = batch;
                this.sample = sample;
                this.sample_kind = None;
                this.pages = selected.pages;
                this.sites = selected.sites;
                this.works = selected.works;
                if !keep || this.runtime.checkpoint.is_none() {
                    this.checkpoint();
                }
                this.activate_item(selected.item, window, cx);
                for (name, keys) in [
                    ("style-added", selected.added),
                    ("style-removed", selected.removed),
                ] {
                    if !keys.is_empty() {
                        this.status.push_str(&format!(
                            "  {} {} {}  {}",
                            label(name),
                            keys.len(),
                            label("style-count"),
                            keys.join(", ")
                        ));
                    }
                }
                this.refresh(cx);
            });
        })
        .detach();
        cx.notify();
    }

    // A saved CSL or journal dictionary change affects both windows even
    // when the manager stays open. Keep the library's local style trial.
    fn refresh_after_save(&mut self, cx: &mut Context<Self>) {
        // A closed library has no detail preview to refresh.
        let _ = self.owner.update(cx, |main, cx| {
            main.style_session.detail.invalidate();
            cx.notify();
        });
        self.refresh(cx);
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
        if !self.runtime.loaded || self.works.is_empty() {
            return;
        }
        let editing = self.editor.is_some();
        let example = self.editor.as_ref().and_then(|draft| draft.example());
        let plan = self.plan.clone();
        let review = self.review;
        let id = self.selected.clone();
        let pinned = self.pinned.clone();
        let locale = self.locale.clone();
        let mut works = self.works.clone();
        let pages = self.pages.clone();
        let mut sites = self.sites.clone();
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
                (
                    catalog.resolve(&id)?,
                    pinned.filter(|p| !editing && *p != id),
                )
            };
            let changed = revision.is_some_and(|r| r != current.revision && current.info.id == id);
            let pages = if let Some(sample) = example {
                works = vec![sample.reference()?];
                sites.clear();
                Vec::new()
            } else {
                pages
            };
            let notes = if example.is_some() {
                Vec::new()
            } else {
                journals::apply(&mut works)?
            };
            let mut primary = model::format_sites(&current.xml, &locale, &works, &pages, &sites)?;
            primary.warnings.extend(notes.clone());
            preflight::prepare(&mut primary, &works);
            let extra = other.map(|other| {
                let style = catalog.resolve(&other)?;
                let mut result = model::format_sites(&style.xml, &locale, &works, &pages, &sites)?;
                result.warnings.extend(notes);
                preflight::prepare(&mut result, &works);
                reference_citation::Result::Ok(result)
            });
            reference_citation::Result::Ok((primary, extra, changed, current.revision))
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
                    Ok((primary, other, changed, revision)) => {
                        this.runtime.rendered_revision = revision;
                        if editing && this.plan.is_none() {
                            this.comparison = Some(primary);
                            return;
                        }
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
                    Err(error) if example.is_some() => this.status = editor::example_error(error),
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
            main.style_session.detail.follow_manager();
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
        if self.busy
            || !action.available_for_source(self.sample, self.runtime.batch.is_some())
            || action.blocked_by_locator(self.locator.read(cx).is_composing())
        {
            return;
        }
        self.status.clear();
        cx.notify();
        match action {
            Action::Papers => self.papers(window, cx),
            Action::Quarto => self.bibliography(window, cx),
            Action::Filter(f) => {
                self.filters = f;
                self.sidebar.catalog_scroll = Default::default();
            }
            Action::Reset => {
                self.sidebar.catalog_scroll = Default::default();
                self.filters = Default::default();
                self.search
                    .update(cx, |input, cx| input.set_value("", window, cx));
            }
            Action::Reload | Action::UseSelection | Action::AppendSelection => {
                if let Some(owner) = self.owner.upgrade() {
                    let main = owner.read(cx);
                    if main.database != self.db || !main.results.ready || main.query.in_trash() {
                        self.status = label("styles-pick").into();
                        return;
                    }
                    let selection = main.style_selection();
                    // Saving an edit selects that one work in the library. Only
                    // the explicit selection command changes the manuscript.
                    if matches!(action, Action::AppendSelection) {
                        let current = if self.sample {
                            &[][..]
                        } else {
                            &self.works[..]
                        };
                        match writing::append_ids(current, main.results.picks.ids()) {
                            Ok(ids) => self.reload(
                                ids,
                                selection,
                                None,
                                writing::Reload::Append,
                                window,
                                cx,
                            ),
                            Err(key) => self.status = label(key).into(),
                        }
                        return;
                    }
                    let (ids, batch) = if matches!(action, Action::UseSelection) {
                        if main.results.picks.ids().is_empty() {
                            self.status = label("styles-pick").into();
                            return;
                        }
                        (main.results.picks.ids().to_vec(), None)
                    } else if let Some(source) = &self.runtime.batch {
                        (Vec::new(), Some(source.clone()))
                    } else {
                        let mut seen = std::collections::HashSet::new();
                        (
                            self.works
                                .iter()
                                .map(|w| w.id)
                                .filter(|id| seen.insert(*id))
                                .collect(),
                            None,
                        )
                    };
                    self.reload(
                        ids,
                        selection,
                        batch,
                        writing::Reload::Reconcile,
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
                    self.sites.clear();
                    self.activate_item(0, window, cx);
                    self.refresh(cx);
                }
            }
            Action::Item(i) => self.activate_item(i, window, cx),
            Action::Site(edit) => {
                if !self.sample
                    && self.plan.is_none()
                    && self.editor.is_none()
                    && let Some(item) =
                        edit.apply(&mut self.works, &mut self.pages, &mut self.sites, self.item)
                {
                    self.activate_item(item, window, cx);
                    self.refresh(cx);
                }
            }
            Action::Move(from, to) => {
                if reorder(&mut self.works, &mut self.pages, from, to) {
                    if !manuscript::valid_sites(&self.works, &self.sites) {
                        reorder(&mut self.works, &mut self.pages, to, from);
                        self.status = label("site-duplicate").into();
                        return;
                    }
                    self.activate_item(to, window, cx);
                    self.refresh(cx);
                }
            }
            Action::Open(i) if !self.sample => self.correct(i, window, cx),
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
            Action::Preflight(other) => self.check_submission(other, window, cx),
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

impl Manager {
    fn correct(&mut self, item: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.plan.is_some() || self.editor.is_some() || self.discard_stale(cx) {
            return;
        }
        let Some(work) = self.works.get(item).cloned() else {
            return;
        };
        self.activate_item(item, window, cx);
        self.busy = true;
        self.runtime.generation += 1;
        let generation = self.runtime.generation;
        let db = self.db.clone();
        let job =
            cx.background_spawn(async move { manuscript::current(&db, &work).then_some(work) });
        cx.spawn(async move |view, cx| {
            let fresh = job.await;
            // A closed window or superseded preview cannot start a new edit.
            let _ = view.update(cx, move |manager, cx| {
                if manager.runtime.generation != generation {
                    return;
                }
                manager.busy = false;
                cx.notify();
                if manager.discard_stale(cx) {
                    return;
                }
                let Some(work) = fresh else {
                    manager.runtime.loaded = false;
                    manager.discard_stale(cx);
                    return;
                };
                let owner = manager.owner.clone();
                let opened = manager.runtime.main.update(cx, move |_, main, cx| {
                    if main.has_active_dialog(cx) {
                        return false;
                    }
                    owner
                        .update(cx, |library, cx| {
                            if library.query.in_trash()
                                || !library.results.ready
                                || library.unavailable
                                || library.editor.saving
                                || library.editor.composing(cx)
                                || library.classification.busy()
                                || library.inspector.pending().is_some()
                                || library
                                    .editing
                                    .as_ref()
                                    .is_some_and(|edit| edit.original.id != work.id)
                            {
                                return false;
                            }
                            main.activate_window();
                            // A collection or saved search may contain a work outside
                            // the visible query. Leave filters and drafts intact.
                            if library.editing.is_none() {
                                library.open_detail(work, main, cx);
                            }
                            library.resume_edit(main, cx);
                            crate::ui::dock::activate(cx.entity_id(), cx);
                            true
                        })
                        .unwrap_or(false)
                });
                if matches!(opened, Ok(true)) {
                    manager.runtime.loaded = false;
                    manager.preview = None;
                    manager.comparison = None;
                    manager.status = label("styles-correcting").into();
                } else {
                    manager.status = label("styles-edited").into();
                }
            });
        })
        .detach();
    }
}
