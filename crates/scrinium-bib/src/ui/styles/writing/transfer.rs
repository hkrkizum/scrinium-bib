//! A one-off addition of references. Never replace a saved list, its pages,
//! its tracked export or the clipboard with the project bibliography.
use super::{Active, Manager, Reference, label, transfer_ids};
use crate::services::publishing::projects;
use crate::ui::theme::{ACCENT, ERROR, rgb};
use gpui::{Context, WeakEntity, Window, div, prelude::*, px};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};
use std::path::PathBuf;

struct Transfer {
    owner: WeakEntity<Manager>,
    db: PathBuf,
    generation: u64,
    works: Vec<Reference>,
    active: Option<Active>,
    destinations: projects::Catalog,
    selected: Option<usize>,
    review: Option<projects::Review>,
    busy: bool,
    error: Option<&'static str>,
}

impl Manager {
    pub(in crate::ui::styles) fn transfer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy
            || self.sample
            || self.works.is_empty()
            || self.stale(cx)
            || self.locator.read(cx).is_composing()
            || window.has_active_dialog(cx)
        {
            return;
        }
        let db = self.db.clone();
        let owner = cx.weak_entity();
        let panel = cx.new(|cx| {
            let read = cx.background_spawn(async move { projects::load(&db) });
            cx.spawn(async move |view, cx| {
                let result = read.await;
                // The user may close this window without selecting a project.
                let _ = view.update(cx, |this: &mut Transfer, cx| {
                    this.busy = false;
                    match result {
                        Ok(catalog) => {
                            let selected = catalog
                                .projects
                                .iter()
                                .position(|p| Some(&p.name) == catalog.active.as_ref());
                            this.destinations = catalog;
                            if let Some(index) = selected {
                                this.select(index, cx);
                            }
                        }
                        Err(key) => this.error = Some(key),
                    }
                    cx.notify();
                });
            })
            .detach();
            Transfer {
                owner,
                db: self.db.clone(),
                generation: self.runtime.generation,
                works: self.works.clone(),
                active: self.runtime.paper.clone(),
                destinations: projects::Catalog::default(),
                selected: None,
                review: None,
                busy: true,
                error: None,
            }
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            let busy = panel.read(cx).busy;
            dialog
                .title(label("paper-to-project"))
                .centered()
                .w(px(630.))
                .overlay_closable(false)
                .close_button(!busy)
                .keyboard(!busy)
                .child(panel.clone())
        });
    }
}

impl Transfer {
    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(project) = self.destinations.projects.get(index).cloned() else {
            return;
        };
        if self.busy {
            return;
        }
        self.selected = Some(index);
        self.busy = true;
        self.error = None;
        self.review = None;
        let db = self.db.clone();
        let active = self.active.clone();
        let works = self.works.clone();
        let job = cx.background_spawn(async move {
            let ids = transfer_ids(&db, &works, active.as_ref())?;
            projects::preview(&db, &project, projects::Change::Add(ids))
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            // Closing the editor discards the read-only preview.
            let _ = view.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(review) => this.review = Some(review),
                    Err(key) => this.error = Some(key),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.review.clone() else {
            return;
        };
        if self.busy || !review.changed() {
            return;
        }
        let Some(manager) = self.owner.upgrade() else {
            return;
        };
        let manager = manager.read(cx);
        if manager.stale(cx) || manager.busy || manager.runtime.generation != self.generation {
            self.error = Some("paper-stale");
            cx.notify();
            return;
        }
        self.busy = true;
        self.error = None;
        let db = self.db.clone();
        let works = self.works.clone();
        let active = self.active.clone();
        let job = cx.background_spawn(async move {
            transfer_ids(&db, &works, active.as_ref())?;
            projects::apply(&db, &review)?;
            Ok(review.before.name)
        });
        cx.spawn_in(window, async move |view, cx| {
            let result: Result<_, &'static str> = job.await;
            // A closed manager cannot forward UI state to a new library.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                let name = match result {
                    Ok(name) => name,
                    Err(key) => {
                        this.error = Some(key);
                        this.review = None;
                        cx.notify();
                        return;
                    }
                };
                let _ = this.owner.update(cx, |manager, cx| {
                    manager.status = format!("{}   {name}", label("paper-transferred"));
                    let _ = manager.owner.update(cx, |library, cx| {
                        if library.database == manager.db {
                            library.load_projects(cx);
                        }
                    });
                    cx.notify();
                });
                window.close_dialog(cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn picker(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let owner = cx.entity();
        let active = self
            .selected
            .and_then(|index| self.destinations.projects.get(index));
        let title = active.map_or(label("paper-choose"), |project| &project.name);
        Button::new("paper-destination")
            .small()
            .outline()
            .dropdown_caret(true)
            .label(crate::ui::styles::view::short(title, 40))
            .disabled(self.busy)
            .dropdown_menu(move |mut menu, _, cx| {
                menu = menu.max_h(px(260.)).scrollable(true);
                let panel = owner.read(cx);
                for (i, project) in panel.destinations.projects.iter().enumerate() {
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(project.name.clone())
                            .checked(panel.selected == Some(i))
                            .on_click(move |_, _, cx| {
                                owner.update(cx, |this, cx| this.select(i, cx))
                            }),
                    );
                }
                menu
            })
    }
}

impl Render for Transfer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let target = self
            .selected
            .and_then(|i| self.destinations.projects.get(i));
        v_flex()
            .w_full()
            .gap_2()
            .text_size(px(14.))
            .child(label("paper-transfer-note"))
            .when(!self.destinations.projects.is_empty(), |panel| {
                panel.child(self.picker(cx))
            })
            .when_some(target, |panel, project| {
                panel.child(div().text_color(rgb(ACCENT)).child(format!(
                    "{}   {}",
                    project.format.label(),
                    project.path.display()
                )))
            })
            .when_some(self.review.as_ref(), |panel, review| {
                if !review.changed() {
                    return panel.child(label("sync-same"));
                }
                let added = review
                    .keys
                    .iter()
                    .skip(review.before.count())
                    .map(|key| format!("@{key}"))
                    .collect::<Vec<_>>();
                panel.child(
                    div()
                        .id("paper-changes")
                        .max_h(px(220.))
                        .overflow_y_scroll()
                        .child(format!(
                            "{} {}   {}\n\n{}\n{}\n{}\n{}",
                            label("paper-add-count"),
                            added.len(),
                            added.join(", "),
                            label("paper-before"),
                            review.old_text,
                            label("paper-after"),
                            review.new_text
                        )),
                )
            })
            .when(self.busy, |panel| panel.child(label("paper-wait")))
            .when_some(self.error, |panel, key| {
                panel.child(div().text_color(rgb(ERROR)).child(label(key)))
            })
            .child(div().child(label("paper-new-project")))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("paper-apply")
                            .small()
                            .primary()
                            .label(label("paper-apply"))
                            .disabled(
                                self.busy
                                    || !self.review.as_ref().is_some_and(projects::Review::changed),
                            )
                            .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))),
                    )
                    .child(
                        Button::new("paper-cancel")
                            .small()
                            .ghost()
                            .label(label("style-cancel"))
                            .disabled(self.busy)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}
