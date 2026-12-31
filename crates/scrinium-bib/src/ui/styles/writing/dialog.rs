//! A manuscript is opened only after the user has seen its current membership.
use super::*;
use crate::ui::theme::rgb;
use crate::ui::theme::{ACCENT, ERROR};
use gpui::{Context, Div, Entity, WeakEntity, Window, div, prelude::*, px};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};
use std::path::PathBuf;

struct Shelf {
    owner: WeakEntity<Manager>,
    db: PathBuf,
    generation: u64,
    name: Entity<InputState>,
    saved: BTreeMap<String, Paper>,
    alternatives: Vec<batch::Target>,
    active: Option<Active>,
    can_save: bool,
    busy: bool,
    error: Option<&'static str>,
    confirm: Option<Confirm>,
}

enum Confirm {
    Update(String),
    Delete(String),
    Open(String, Box<Comparison>),
    Rebind(String, Box<batch::Target>),
}

struct Inspection {
    name: String,
    paper: Paper,
    comparison: Comparison,
    alternatives: Vec<batch::Target>,
    catalog: Catalog,
}

impl Manager {
    pub(in crate::ui::styles) fn papers(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_some() || self.plan.is_some() || window.has_active_dialog(cx) {
            return;
        }
        let db = self.db.clone();
        let owner = cx.weak_entity();
        let can_save = !self.sample && self.preview.is_some() && !self.stale(cx);
        let shelf = cx.new(|cx| {
            let name = cx.new(|cx| InputState::new(window, cx).placeholder(label("paper-name")));
            let read = cx.background_spawn(async move { config::library(&db) });
            cx.spawn(async move |view, cx| {
                let result = read.await;
                // The dialog may have closed during the file read.
                let _ = view.update(cx, |this: &mut Shelf, cx| {
                    this.busy = false;
                    match result {
                        Ok(settings) => this.saved = settings.papers,
                        Err(_) => {
                            this.can_save = false;
                            this.error = Some("paper-read-error");
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
            Shelf {
                owner,
                db: self.db.clone(),
                generation: self.runtime.generation,
                name,
                active: self.runtime.paper.clone(),
                can_save,
                saved: BTreeMap::new(),
                alternatives: Vec::new(),
                busy: true,
                error: None,
                confirm: None,
            }
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            let busy = shelf.read(cx).busy;
            dialog
                .title(label("paper-heading"))
                .centered()
                .w(px(740.))
                .overlay_closable(false)
                .close_button(!busy)
                .keyboard(!busy)
                .child(shelf.clone())
        });
    }
}

impl Shelf {
    fn fail(&mut self, message: &'static str, cx: &mut Context<Self>) {
        self.busy = false;
        self.error = Some(message);
        cx.notify();
    }

    fn persist(
        &mut self,
        target: Option<String>,
        delete: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let (name, expected) = if let Some(name) = target {
            let Some(saved) = self.saved.get(&name).cloned() else {
                return self.fail("paper-stale", cx);
            };
            if !delete
                && self
                    .active
                    .as_ref()
                    .is_none_or(|p| p.name != name || !p.current(&self.saved))
            {
                return self.fail("paper-stale", cx);
            }
            (name, Some(saved))
        } else {
            let Some(name) = guard::valid_name(self.name.read(cx)) else {
                return self.fail("paper-invalid-name", cx);
            };
            if self.saved.contains_key(&name) {
                return self.fail("paper-name-used", cx);
            }
            (name, None)
        };
        let Some(manager) = self.owner.upgrade() else {
            return;
        };
        let manager = manager.read(cx);
        let (next, works) = if delete {
            (None, Vec::new())
        } else {
            if !self.can_save || manager.stale(cx) || self.generation != manager.runtime.generation
            {
                return self.fail("paper-stale", cx);
            }
            let Some(next) = manager.capture() else {
                return self.fail("paper-limit", cx);
            };
            let Ok(next) = with_identity(next, expected.as_ref()) else {
                return self.fail("paper-save-error", cx);
            };
            (Some(next), manager.works.clone())
        };
        self.busy = true;
        cx.notify();
        let db = self.db.clone();
        let task = cx.background_spawn(async move {
            if !delete && !unchanged(&db, &works) {
                return Err("paper-stale");
            }
            write(&db, &name, expected.as_ref(), next.as_ref()).map_err(|error| {
                if error.kind() == io::ErrorKind::AlreadyExists {
                    "paper-stale"
                } else {
                    "paper-save-error"
                }
            })?;
            Ok((name, next))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            // Do not activate a new manager if this window was closed.
            let _ = view.update_in(cx, |this, window, cx| {
                let (name, next) = match result {
                    Ok(value) => value,
                    Err(e) => return this.fail(e, cx),
                };
                let _ = this.owner.update(cx, |manager, cx| {
                    if let Some(paper) = next {
                        manager.bind(Active { name, paper });
                        manager.status = label("paper-saved").into();
                    } else {
                        detach_deleted(
                            &mut manager.runtime.paper,
                            &mut manager.runtime.checkpoint,
                            &name,
                        );
                        manager.status = label("paper-deleted").into();
                    }
                    cx.notify();
                });
                window.close_dialog(cx);
            });
        })
        .detach();
    }

    fn inspect(
        &mut self,
        name: String,
        commit: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        if commit.is_some()
            && let Some(owner) = self.owner.upgrade()
            && owner.read(cx).dirty()
        {
            let shelf = cx.weak_entity();
            owner.update(cx, |manager, cx| {
                manager.protect(window, cx, move |window, cx, saved| {
                    if let Some(shelf) = shelf.upgrade() {
                        shelf.update(cx, |this, cx| {
                            if let Some(active) = saved {
                                let same = active.name == name;
                                this.saved.insert(active.name.clone(), active.paper.clone());
                                this.active = Some(active);
                                if same {
                                    // Saving the current paper superseded the reviewed version.
                                    window.close_dialog(cx);
                                    return;
                                }
                            }
                            this.inspect_approved(name, commit, window, cx);
                        });
                    }
                });
            });
            return;
        }
        self.inspect_approved(name, commit, window, cx);
    }

    fn inspect_approved(
        &mut self,
        name: String,
        commit: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(paper) = self.saved.get(&name).cloned() else {
            return self.fail("paper-stale", cx);
        };
        let Some(owner) = self.owner.upgrade() else {
            return self.fail("paper-stale", cx);
        };
        let manager = owner.read(cx);
        let fallback = manager.selected.clone();
        // A pending locator preview can finish before inspection. It does not
        // change the paper we review, but still must not enable a stale save.
        if !self.can_save && commit.is_none() {
            self.generation = manager.runtime.generation;
        }
        let db = self.db.clone();
        self.busy = true;
        self.error = None;
        cx.notify();
        let task = cx.background_spawn(async move {
            let settings = config::library(&db).map_err(|_| "paper-read-error")?;
            if settings.papers.get(&name) != Some(&paper) {
                return Err("paper-stale");
            }
            let catalog =
                Catalog::open(super::super::catalog_dir()).map_err(|_| "styles-catalog")?;
            let comparison = compare(&db, &settings, &paper, &catalog, &fallback)?;
            let alternatives = if comparison.source_error.is_some()
                && let Some(origin) = &paper.origin
            {
                let (searches, views) = batch::targets(&settings);
                searches
                    .into_iter()
                    .chain(views)
                    .filter(|target| target.compatible(origin))
                    .collect()
            } else {
                Vec::new()
            };
            Ok(Inspection {
                alternatives,
                name,
                paper,
                comparison,
                catalog,
            })
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            // Opening the paper elsewhere does not adopt an old review.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                cx.notify();
                let inspection = match result {
                    Ok(value) => value,
                    Err(key) => return this.fail(key, cx),
                };
                let same = matches!(
                    &this.confirm,
                    Some(Confirm::Open(name, shown))
                        if *name == inspection.name && **shown == inspection.comparison
                );
                if !same || commit.is_none() {
                    this.alternatives = inspection.alternatives;
                    this.confirm = Some(Confirm::Open(
                        inspection.name,
                        Box::new(inspection.comparison),
                    ));
                    if commit.is_some() {
                        this.fail("paper-stale", cx);
                    }
                    return;
                }
                if let Some(add) = commit {
                    match this.apply(inspection, add, window, cx) {
                        Ok(()) => window.close_dialog(cx),
                        Err(key) => this.fail(key, cx),
                    }
                }
            });
        })
        .detach();
    }

    fn apply(
        &self,
        inspection: Inspection,
        include_new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        let Inspection {
            name,
            paper,
            comparison,
            catalog,
            ..
        } = inspection;
        let style = comparison
            .style
            .style_id(&paper)
            .ok_or("paper-no-style")?
            .to_owned();
        let sites = comparison.review.sites.clone();
        let (works, pages) =
            resolve_members(comparison.review, include_new).ok_or("paper-limit")?;
        self.owner
            .update(cx, |manager, cx| {
                if manager.busy || manager.runtime.generation != self.generation {
                    return Err("paper-stale");
                }
                let owner = manager.owner.upgrade().ok_or("paper-stale")?;
                let library = owner.read(cx);
                if let Some(key) = activation_error(
                    &manager.db,
                    &library.database,
                    library.results.ready,
                    library.query.in_trash(),
                ) {
                    return Err(key);
                }
                let selection = library.style_selection();
                manager.selected = style;
                manager.locale.clone_from(&paper.locale);
                manager.catalog = Some(catalog);
                manager.pinned = None;
                manager.sample = false;
                manager.sample_kind = None;
                manager.runtime.loaded = true;
                manager.runtime.selection = selection;
                manager.bind(Active { name, paper });
                manager.works = works;
                manager.pages = pages;
                manager.sites = sites;
                manager.status.clear();
                manager.activate_item(0, window, cx);
                manager.refresh(cx);
                Ok(())
            })
            .map_err(|_| "paper-stale")?
    }
}

fn command(id: &'static str, busy: bool) -> Button {
    Button::new(id)
        .small()
        .outline()
        .disabled(busy)
        .label(label(id))
}

impl Shelf {
    fn list(&self, cx: &Context<Self>) -> Div {
        let mut list = v_flex().gap_2().w_full();
        if let Some(active) = &self.active {
            let name = active.name.clone();
            let stale = !active.current(&self.saved);
            list = list.child(
                h_flex()
                    .gap_2()
                    .child(label("paper-active"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(ACCENT))
                            .child(name.clone()),
                    )
                    .child(
                        command("paper-update", self.busy || !self.can_save || stale).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.confirm = Some(Confirm::Update(name.clone()));
                                this.error = None;
                                cx.notify();
                            }),
                        ),
                    ),
            );
            if stale && !self.busy && self.error.is_none() {
                list = list.child(div().text_color(rgb(ERROR)).child(label("paper-stale")));
            }
        }
        if self.can_save {
            list =
                list.child(
                    h_flex()
                        .gap_2()
                        .child(
                            div().flex_1().min_w_0().child(
                                Input::new(&self.name)
                                    .small()
                                    .disabled(self.busy)
                                    .aria_label(label("paper-name")),
                            ),
                        )
                        .child(
                            command(
                                if self.active.is_some() {
                                    "paper-duplicate"
                                } else {
                                    "paper-save"
                                },
                                self.busy,
                            )
                            .primary()
                            .on_click(cx.listener(
                                |this, _, window, cx| this.persist(None, false, window, cx),
                            )),
                        ),
                );
        } else if !self.busy && self.error.is_none() {
            let sample = self
                .owner
                .upgrade()
                .is_some_and(|owner| owner.read(cx).sample);
            list = list.child(label(if sample {
                "paper-sample"
            } else {
                "paper-no-preview"
            }));
        }
        let mut rows = v_flex()
            .gap_1()
            .w_full()
            .h(px(200.))
            .id("paper-items")
            .overflow_y_scroll();
        if self.saved.is_empty() && !self.busy && self.error.is_none() {
            rows = rows.child(label("paper-empty"));
        }
        for (i, (name, paper)) in self.saved.iter().enumerate() {
            let open = name.clone();
            let delete = name.clone();
            rows = rows.child(
                h_flex()
                    .flex_none()
                    .w_full()
                    .gap_2()
                    .child(div().min_w_0().flex_1().truncate().child(name.clone()))
                    .child(format!("{} {}", paper.entries.len(), label("style-count")))
                    .child(
                        Button::new(("paper-load", i))
                            .small()
                            .outline()
                            .disabled(self.busy)
                            .label(label("paper-load"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.inspect(open.clone(), None, window, cx)
                            })),
                    )
                    .child(
                        Button::new(("paper-remove", i))
                            .small()
                            .ghost()
                            .disabled(self.busy)
                            .label(label("paper-remove"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.confirm = Some(Confirm::Delete(delete.clone()));
                                this.error = None;
                                cx.notify();
                            })),
                    ),
            );
        }
        list.child(rows)
    }

    fn relink_menu(&self, name: &str, cx: &Context<Self>) -> impl IntoElement + use<> {
        let owner = cx.entity();
        let name = name.to_owned();
        let names = self
            .alternatives
            .iter()
            .map(|v| v.name().to_owned())
            .collect::<Vec<_>>();
        command("paper-relink", self.busy)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.min_w(px(200.)).max_h(px(290.)).scrollable(true);
                for (index, caption) in names.iter().enumerate() {
                    let name = name.clone();
                    let owner = owner.clone();
                    menu = menu.item(PopupMenuItem::new(caption.clone()).on_click(
                        move |_, _, cx| {
                            owner.update(cx, |this, cx| {
                                if let Some(target) = this.alternatives.get(index) {
                                    this.confirm = Some(Confirm::Rebind(
                                        name.clone(),
                                        Box::new(target.clone()),
                                    ));
                                    cx.notify();
                                }
                            })
                        },
                    ));
                }
                menu
            })
    }

    fn relink(
        &mut self,
        name: String,
        target: batch::Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let Some(expected) = self.saved.get(&name).cloned() else {
            return self.fail("paper-stale", cx);
        };
        let path = self.db.clone();
        self.busy = true;
        self.error = None;
        cx.notify();
        let task = cx.background_spawn(async move {
            batch::rebind(&path, &name, &expected, &target).map(|updated| (name, expected, updated))
        });
        cx.spawn_in(window, async move |view, cx| {
            let outcome = task.await;
            // A closed shelf must not activate a different manuscript.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                let (name, expected, next) = match outcome {
                    Ok(values) => values,
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                        return this.fail("paper-stale", cx);
                    }
                    Err(_) => return this.fail("paper-save-error", cx),
                };
                let update = |current: &mut Option<Active>| {
                    if let Some(active) = current
                        && active.name == name
                        && active.paper == expected
                    {
                        active.paper.origin.clone_from(&next.origin);
                    }
                };
                update(&mut this.active);
                // Preserve unsaved order and pages if this is the working paper.
                let _ = this.owner.update(cx, |manager, cx| {
                    update(&mut manager.runtime.paper);
                    cx.notify();
                });
                this.saved.insert(name.clone(), next);
                this.confirm = None;
                this.inspect(name, None, window, cx);
            });
        })
        .detach();
    }

    fn confirmation(&self, action: &Confirm, cx: &Context<Self>) -> Div {
        let mut panel = v_flex().gap_2();
        let mut buttons = h_flex().gap_2().justify_end();
        match action {
            Confirm::Delete(name) | Confirm::Update(name) => {
                let delete = matches!(action, Confirm::Delete(_));
                let name = name.clone();
                panel = panel
                    .child(div().truncate().text_color(rgb(ACCENT)).child(name.clone()))
                    .child(label(if delete {
                        "paper-keep"
                    } else {
                        "paper-overwrite"
                    }));
                let button = command(
                    if delete {
                        "paper-confirm-delete"
                    } else {
                        "paper-confirm-save"
                    },
                    self.busy,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.persist(Some(name.clone()), delete, window, cx)
                }));
                buttons = buttons.child(if delete {
                    button.danger()
                } else {
                    button.primary()
                });
            }
            Confirm::Rebind(name, target) => {
                let name = name.clone();
                let target = target.clone();
                panel = panel
                    .child(div().truncate().child(name.clone()))
                    .child(label("paper-relink-confirm"))
                    .child(
                        div()
                            .truncate()
                            .text_color(rgb(ACCENT))
                            .child(target.name().to_owned()),
                    );
                buttons =
                    buttons.child(command("paper-relink-save", self.busy).primary().on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.relink(name.clone(), *target.clone(), window, cx)
                        }),
                    ));
            }
            Confirm::Open(name, comparison) => {
                if !self.alternatives.is_empty() {
                    buttons = buttons.child(self.relink_menu(name, cx));
                }
                let review = &comparison.review;
                if let Some(paper) = self.saved.get(name) {
                    let content = details(paper, comparison);
                    panel = panel
                        .child(div().truncate().text_color(rgb(ACCENT)).child(format!(
                            "{}   {} {}",
                            name,
                            paper.entries.len(),
                            label("style-count")
                        )))
                        .child(
                            div()
                                .h(px(206.))
                                .id("paper-diff")
                                .overflow_y_scroll()
                                .child(content),
                        )
                        .child(label("paper-replace"));
                }
                let open = name.clone();
                let blocked = self.busy || comparison.style == StyleState::Unavailable;
                let key = if review.missing.is_empty() {
                    "paper-confirm-open"
                } else {
                    "paper-open-remaining"
                };
                buttons = buttons.child(
                    command(key, blocked || review.works.is_empty())
                        .primary()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.inspect(open.clone(), Some(false), window, cx)
                        })),
                );
                if !review.added.is_empty() {
                    let add = name.clone();
                    let over = review.works.len() + review.added.len() > 1000;
                    if over {
                        panel = panel.child(label("paper-limit"));
                    }
                    let caption = if review.works.is_empty() {
                        "paper-open-new"
                    } else {
                        "paper-add-new"
                    };
                    buttons = buttons.child(command(caption, blocked || over).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.inspect(add.clone(), Some(true), window, cx)
                        }),
                    ));
                }
            }
        }
        panel.child(
            buttons.child(command("paper-back", self.busy).on_click(cx.listener(
                |this, _, _, cx| {
                    this.confirm = None;
                    this.error = None;
                    cx.notify();
                },
            ))),
        )
    }
}

fn details(paper: &Paper, comparison: &Comparison) -> Div {
    let review = &comparison.review;
    let locale = if paper.locale.is_empty() {
        label("style-auto")
    } else {
        &paper.locale
    };
    let mut lines = vec![format!(
        "{}   {} {}   {} {}",
        paper.style,
        label("paper-version"),
        paper.revision.chars().take(12).collect::<String>(),
        label("paper-language"),
        locale
    )];
    if let Some(source) = &paper.origin {
        let current = comparison
            .source_name
            .as_deref()
            .unwrap_or_else(|| source.name());
        lines.push(format!("{}   {}", label("paper-source"), current));
    }
    let count = lines.len();
    match &comparison.style {
        StyleState::Fallback { id, revision } => lines.push(format!(
            "{}  {id}  {} {:.12}",
            label("paper-style-missing"),
            label("paper-version"),
            revision
        )),
        StyleState::Changed(revision) => lines.push(format!(
            "{}  {} {:.12}",
            label("paper-style-changed"),
            label("paper-version"),
            revision
        )),
        StyleState::Unavailable => lines.push(label("paper-no-style").to_owned()),
        StyleState::Ready => {}
    }
    if let Some(key) = comparison.source_error {
        lines.push(format!(
            "{}  {}",
            label("paper-unavailable"),
            batch::text(key)
        ));
    }
    let renamed = review
        .renamed
        .iter()
        .map(|(old, new)| format!("@{old} -> @{new}"))
        .collect::<Vec<_>>();
    let added = review
        .added
        .iter()
        .map(|work| work.citation_key.publication().to_owned())
        .collect::<Vec<_>>();
    for (key, items) in [
        ("paper-missing", &review.missing),
        ("paper-renamed", &renamed),
        ("paper-changed", &review.changed),
        ("paper-departed", &review.departed),
        ("paper-added", &added),
    ] {
        if !items.is_empty() {
            lines.push(format!(
                "{} ({})   {}",
                label(key),
                items.len(),
                items.join(", ")
            ));
        }
    }
    if let Some(key) = empty_notice(review) {
        lines.push(label(key).to_owned());
    }
    if lines.len() == count {
        lines.push(label("paper-same").to_owned());
    }
    lines.push(label("paper-label").to_owned());
    let mut site = 1;
    lines.extend(paper.entries.iter().enumerate().map(|(i, e)| {
        if e.new_site {
            site += 1;
        }
        format!(
            "{}.   {} {}   @{}   {}",
            i + 1,
            label("site-position"),
            site,
            e.key,
            e.page
        )
    }));
    div().child(lines.join("\n"))
}

impl Render for Shelf {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match &self.confirm {
            Some(action) => self.confirmation(action, cx),
            None => self.list(cx),
        };
        v_flex()
            .w_full()
            .text_size(px(14.))
            .gap_2()
            .child(body)
            .when(self.busy, |panel| panel.child(label("paper-wait")))
            .when_some(self.error, |panel, key| {
                panel.child(div().text_color(rgb(ERROR)).child(label(key)))
            })
    }
}
