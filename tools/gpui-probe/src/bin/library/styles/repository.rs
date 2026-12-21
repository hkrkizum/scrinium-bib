//! Keep all searches local. Only explicit refresh and review access Zotero.
mod list;
mod panel;
#[cfg(test)]
mod tests;

use std::{cell::Cell, collections::HashMap, rc::Rc, sync::LazyLock};

use gpui::{
    Context, Entity, ScrollStrategy, UniformListScrollHandle, WeakEntity, Window, prelude::*, px,
};
use gpui_kit::component::{
    WindowExt as _,
    input::{InputEvent, InputState},
};
use reference_citation::catalog::Catalog;

use self::list::{Kind, List, Scope};
use super::{contract::Manager, feed};

fn label(key: &'static str) -> &'static str {
    static TEXT: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
        include_str!("repository/ja.tsv")
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .collect()
    });
    TEXT.get(key).copied().unwrap_or(key)
}

impl Manager {
    /// Browse a snapshot; only a verified plan can return to the manager.
    pub(super) fn open_repository(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.plan.is_some() || self.editor.is_some() || window.has_active_dialog(cx)
        {
            return;
        }
        let Some(catalog) = self.catalog.clone() else {
            return;
        };
        let owner = cx.weak_entity();
        let generation = self.runtime.generation;
        let panel = cx.new(|cx| Browser::new(owner, generation, catalog, window, cx));
        window.open_dialog(cx, move |dialog, window, cx| {
            let closed = panel.read(cx).closed.clone();
            dialog
                .title(label("title"))
                .centered()
                .w((window.viewport_size().width - px(56.)).min(px(850.)))
                .overlay_closable(false)
                .on_ok(|_, _, _| false)
                .on_close(move |_, _, _| closed.set(true))
                .child(panel.clone())
        });
    }
}

struct Browser {
    owner: WeakEntity<Manager>,
    generation: u64,
    closed: Rc<Cell<bool>>,
    list: List,
    query: Entity<InputState>,
    scope: Scope,
    rows: Vec<String>,
    scroll: UniformListScrollHandle,
    busy: bool,
    message: String,
    failed: bool,
}

impl Browser {
    fn new(
        owner: WeakEntity<Manager>,
        generation: u64,
        catalog: Catalog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(label("search")));
        cx.subscribe(&query, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && !input.read(cx).is_composing() {
                this.filter(cx);
            }
        })
        .detach();
        let list = List::new(catalog);
        let rows = list.search("", Scope::All);
        let mut this = Self {
            owner,
            generation,
            closed: Rc::default(),
            list,
            query,
            scope: Scope::All,
            rows,
            scroll: UniformListScrollHandle::new(),
            busy: false,
            message: String::new(),
            failed: false,
        };
        this.load(false, cx);
        this
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        self.rows = self.list.search(&self.query.read(cx).value(), self.scope);
        if !self.rows.is_empty() {
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        cx.notify();
    }

    fn start(&mut self, key: &'static str, cx: &mut Context<Self>) {
        self.message = label(key).into();
        self.failed = false;
        self.busy = true;
        cx.notify();
    }

    fn load(&mut self, online: bool, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.start(if online { "refreshing" } else { "loading" }, cx);
        let task = cx.background_spawn(async move {
            if online {
                feed::refresh().map(Some)
            } else {
                feed::cached()
            }
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            // A closed browser has no list to replace.
            let _ = view.update(cx, |this, cx| {
                this.busy = false;
                this.message = match result {
                    Ok(Some(repo)) => {
                        let removed = this.list.replace(repo);
                        this.filter(cx);
                        if removed > 0 {
                            format!("{removed} {}", label("removed"))
                        } else {
                            label(if online { "updated" } else { "cached" }).into()
                        }
                    }
                    Ok(None) => label("offline").into(),
                    Err(error) => {
                        this.failed = true;
                        format!(
                            "{} {error}",
                            label(if online {
                                "refresh-error"
                            } else {
                                "cache-error"
                            })
                        )
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_to_owner(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut Manager),
    ) {
        if self.closed.get() || !window.has_active_dialog(cx) {
            return;
        }
        if let Some(owner) = self.owner.upgrade()
            && owner.update(cx, |manager, cx| {
                if manager.busy
                    || manager.plan.is_some()
                    || manager.editor.is_some()
                    || manager.runtime.generation != self.generation
                {
                    return false;
                }
                apply(manager);
                manager.refresh(cx);
                true
            })
        {
            self.closed.set(true);
            window.close_dialog(cx);
        } else {
            self.failed = true;
            self.message = crate::label("csl-stale").to_owned();
            cx.notify();
        }
    }

    fn stage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy
            || self.query.read(cx).is_composing()
            || !(1..=128).contains(&self.list.picks.len())
        {
            return;
        }
        let Some(repo) = self.list.remote.clone() else {
            return;
        };
        let catalog = self.list.catalog.clone();
        let ids = self.list.picks.iter().cloned().collect::<Vec<_>>();
        self.start("working", cx);
        let task = cx.background_spawn(async move { feed::stage(&repo, &catalog, &ids) });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            // Dismissing the browser must discard late trials.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(plan) if plan.changes.is_empty() => {
                        this.message = crate::label("csl-import-none").to_owned()
                    }
                    Ok(plan) => this.apply_to_owner(window, cx, move |manager| {
                        manager.status =
                            format!("{} {}", plan.changes.len(), crate::label("csl-review"));
                        manager.plan = Some(plan);
                        manager.review = 0;
                    }),
                    Err(error) => {
                        this.failed = true;
                        this.message = format!("{} {error}", label("failed"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
