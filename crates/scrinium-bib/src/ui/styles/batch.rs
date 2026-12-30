//! Build a complete output batch without navigating the library.
#[cfg(test)]
mod tests;
mod view;

use std::path::PathBuf;

use gpui::{App, Context, Entity, WeakEntity, Window, prelude::*, px};
use gpui_kit::component::{
    WindowExt as _,
    menu::{PopupMenu, PopupMenuItem},
};
use reference_domain::{Label, LabelKind};

use super::LibraryView;
pub(super) use crate::services::batch::{Source, Target, live_ids, rebind, targets};
use crate::{
    config,
    contracts::{Query, Scope},
    services::batch::LIMIT,
};

pub(super) fn text(key: &'static str) -> &'static str {
    crate::i18n::batch(key).unwrap_or(key)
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
        self.results.ready
            && !self.query.in_trash()
            && !self.unavailable
            && !self.style_session.opening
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
