//! The writing destination is scoped to the library and independent of search.
mod check;
mod dialog;
mod panel;
mod record;
mod repair;
#[cfg(test)]
mod tests;

use crate::services::operations::formatting::quarto::project_yaml;
use crate::services::publishing::projects as store;
use crate::ui::{
    LibraryView, ReferenceId,
    contracts::{ProjectCopy, PublishRequest},
    style_clipboard,
    styles::text::label,
    worker::Command,
};
use crate::widgets::disclosure::Disclosure;
use gpui::{Context, Window, prelude::*, px};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
    },
};
use reference_citation::quarto::Format;
use std::path::{Path, PathBuf};

// Owned by the active repair dialog or its one pending approval. Never persisted.
#[derive(Default)]
struct Submission {
    chapters: Vec<PathBuf>,
    output: Option<PathBuf>,
    hide_names: bool,
    filename: String,
}

#[derive(Default)]
pub(super) struct Writing {
    section: Disclosure,
    catalog: store::Catalog,
    error: Option<&'static str>,
    changing: bool,
    pending: usize,
    reload_due: bool,
    showing: Option<String>,
    review: Option<(store::Review, Option<Submission>)>,
    waiting: Vec<String>,
    stale: Vec<String>,
    check_keys: Option<gpui::Task<()>>,
    message: Option<&'static str>,
    page: usize,
}

impl Writing {
    pub(crate) fn busy(&self) -> bool {
        self.changing || self.pending > 0
    }

    fn take_reload(&mut self) -> bool {
        !self.busy() && std::mem::take(&mut self.reload_due)
    }

    // A partial batch says nothing about pending reviews in other projects.
    pub(super) fn project_checked(&mut self, path: &Path, pending: bool) -> bool {
        let Some(project) = self.catalog.projects.iter().find(|p| p.path == path) else {
            return false;
        };
        self.waiting.retain(|name| name != &project.name);
        if pending {
            self.waiting.push(project.name.clone());
        }
        true
    }

    fn accept(&mut self, catalog: store::Catalog) {
        self.review = None;
        self.message = None;
        self.stale.clear();
        self.check_keys = None;
        self.catalog = catalog;
        self.error = None;
    }

    fn reloaded(&mut self, catalog: store::Catalog) {
        // A background check may finish while the user reviews another project.
        // Keep that review and its submission inputs together for this revision.
        let review = self
            .review
            .take()
            .filter(|(review, _)| catalog.projects.contains(review.before()));
        if self
            .displayed()
            .is_some_and(|old| catalog.projects.contains(old))
        {
            self.catalog = catalog;
            self.error = None;
        } else {
            self.accept(catalog);
        }
        self.review = review;
    }
}

impl LibraryView {
    /// A loaded manuscript to pass to the shared preview window.
    pub(crate) fn active_manuscript_project(&self) -> Option<store::Project> {
        if self.writing.changing || self.writing.error.is_some() {
            return None;
        }
        self.writing
            .catalog
            .active()
            .filter(|p| p.is_manuscript())
            .cloned()
    }

    pub(super) fn load_projects(&mut self, cx: &mut Context<Self>) {
        self.writing.reload_due = true;
        self.reload_projects_if_idle(cx);
    }

    pub(super) fn initial_project_load(&mut self, cx: &mut Context<Self>) -> gpui::Task<()> {
        self.project_task(None, true, cx)
    }

    fn reload_projects_if_idle(&mut self, cx: &mut Context<Self>) {
        if self.writing.take_reload() {
            self.change_project(None, true, cx);
        }
    }

    fn change_project(&mut self, name: Option<String>, reload: bool, cx: &mut Context<Self>) {
        if self.writing.busy() {
            return;
        }
        self.project_task(name, reload, cx).detach();
    }

    fn project_task(
        &mut self,
        name: Option<String>,
        reload: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Task<()> {
        self.writing.changing = true;
        let db = self.database.clone();
        let job = cx.background_spawn(async move {
            if reload {
                store::load(&db)
            } else {
                store::select(&db, name.as_deref())
            }
        });
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = job.await;
            // A closed library must not apply the result to the next library.
            let _ = view.update(cx, |this, cx| {
                this.writing.changing = false;
                match result {
                    Ok(catalog) if reload => this.writing.reloaded(catalog),
                    Ok(catalog) => {
                        this.writing.accept(catalog);
                        this.results.notice = Some("project-switched");
                    }
                    Err(key) => {
                        this.writing.error = Some(key);
                        this.results.notice = Some(key);
                    }
                }
                this.reload_projects_if_idle(cx);
                cx.notify();
            });
        })
    }

    /// Return false only in explicit clipboard-only mode. A failed project
    /// load must never silently turn a citation into an unregistered key.
    pub(super) fn copy_into_project(
        &mut self,
        ids: Vec<ReferenceId>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.copy_at(ids, None, cx)
    }

    fn copy_at(
        &mut self,
        ids: Vec<ReferenceId>,
        locator: Option<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.writing.changing || self.writing.error.is_some() {
            self.results.notice = Some(self.writing.error.unwrap_or("project-busy"));
            cx.notify();
            return true;
        }
        let Some(target) = self.writing.catalog.active.clone() else {
            return false;
        };
        let Some(worker) = &self.worker else {
            self.results.notice = Some("action-failed");
            cx.notify();
            return true;
        };
        let request = ProjectCopy {
            publication: PublishRequest {
                session: worker.publication_session(),
                db: self.database.clone(),
                target,
                ids,
                locator,
            },
            selection: self.results.picks.ids().to_vec(),
            generation: self.query.generation,
            ticket: style_clipboard::copies(cx).start(),
        };
        self.results.notice = if self.send(Command::Publish(request)).is_ok() {
            self.writing.pending += 1;
            None
        } else {
            Some("action-failed")
        };
        cx.notify();
        true
    }

    pub(super) fn published(
        &mut self,
        request: ProjectCopy,
        result: Result<store::Published, &'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.writing.pending = self.writing.pending.saturating_sub(1);
        let current = self.results.ready
            && request.current(
                style_clipboard::copies(cx),
                self.query.generation,
                self.results.picks.ids(),
                self.writing.catalog.active.as_deref(),
            );
        match result {
            Ok(output) => {
                self.writing
                    .waiting
                    .retain(|name| name != &request.publication.target);
                self.writing.accept(output.catalog);
                if current {
                    style_clipboard::plain(output.text, cx);
                    let key = if output.added == 0 {
                        "project-again"
                    } else if self
                        .writing
                        .catalog
                        .active()
                        .is_some_and(store::Project::is_manuscript)
                    {
                        "project-word-added"
                    } else {
                        "project-added"
                    };
                    self.results.notice = Some(key);
                    if output.added > 0 {
                        let message = format!(
                            "{}  {}{}  {}",
                            request.publication.target,
                            output.added,
                            label("count"),
                            label(key)
                        );
                        // A burst of copies must not cover the project controls.
                        window.push_notification(
                            crate::ui::feedback::Toast::success(message).id::<ProjectCopy>(),
                            cx,
                        );
                    }
                }
            }
            Err(key) if current => {
                self.results.notice = Some(key);
                window.push_notification(crate::ui::feedback::Toast::warning(label(key)), cx);
            }
            // Obsolete feedback must not replace a newer action's notice.
            Err(_) => {}
        }
        self.reload_projects_if_idle(cx);
        cx.notify();
    }

    pub(super) fn project_menu(
        &self,
        window: &Window,
        icons: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let owner = cx.entity();
        let writing = &self.writing;
        let width = window.viewport_size().width;
        let compact = width < px(1250.);
        let wide = width >= px(1400.);
        let narrow = width < px(super::NARROW_WIDTH);
        let current = writing.catalog.active();
        let manuscript = current.is_some_and(store::Project::is_manuscript);
        let title = if writing.changing {
            label("project-busy")
        } else if writing.error.is_some() {
            label("project-error")
        } else {
            current.map_or(label("project-none"), |p| &p.name)
        };
        let limit = if narrow {
            5
        } else if !wide {
            8
        } else {
            14
        };
        let short = if title.chars().count() > limit {
            format!("{}\u{2026}", title.chars().take(limit).collect::<String>())
        } else {
            title.to_owned()
        };
        let hint = current.map_or_else(
            || label("project-off").to_owned(),
            |p| {
                format!(
                    "{}  |  {}  |  {}",
                    p.name,
                    p.format.label(),
                    p.path.display()
                )
            },
        );
        let enabled = self.opened && !self.unavailable && !writing.busy();
        let mut caption = format!("{}  {short}", label("project-target"));
        if !compact
            && writing.error.is_none()
            && !writing.changing
            && let Some(p) = current
        {
            caption.push_str(&format!("  ({}{})", p.count(), label("count")));
        }
        let button = Button::new("writing-project")
            .small()
            .outline()
            .disabled(!enabled)
            .map(|b| {
                if icons {
                    b.icon(IconName::FileText).accessibility_label(caption)
                } else {
                    b.label(caption)
                }
            })
            .tooltip(hint)
            .dropdown_caret(!icons)
            .dropdown_menu(move |mut menu, _, cx| {
                let projects = &owner.read(cx).writing.catalog;
                let off = owner.clone();
                menu = menu
                    .min_w(px(260.))
                    .max_w(px(510.))
                    .max_h(px(420.))
                    .scrollable(true)
                    .item(
                        PopupMenuItem::new(label("project-off"))
                            .checked(projects.active.is_none())
                            .on_click(move |_, _, cx| {
                                off.update(cx, |this, cx| this.change_project(None, false, cx))
                            }),
                    );
                for p in &projects.projects {
                    let name = p.name.clone();
                    let view = owner.clone();
                    let caption = format!(
                        "{}   {}{}   {}",
                        name,
                        p.count(),
                        label("count"),
                        p.format.label()
                    );
                    menu = menu.item(
                        PopupMenuItem::new(caption)
                            .checked(projects.active.as_ref() == Some(&name))
                            .on_click(move |_, _, cx| {
                                view.update(cx, |this, cx| {
                                    this.change_project(Some(name.clone()), false, cx)
                                })
                            }),
                    );
                }
                menu = menu.separator();
                if let Some(p) = projects.active() {
                    if p.is_manuscript() {
                        let view = owner.clone();
                        menu = menu.item(PopupMenuItem::new(label("project-word-open")).on_click(
                            move |_, _, cx| {
                                view.update(cx, |this, cx| this.open_word_manuscript(cx))
                            },
                        ));
                        let owner = owner.clone();
                        menu =
                            menu.item(PopupMenuItem::new(label("project-syntax-edit")).on_click(
                                move |_, window, cx| {
                                    owner.update(cx, |this, cx| {
                                        if let Some(p) = this.writing.catalog.active() {
                                            // The popup disappears as the dialog opens.
                                            // Restore shortcuts to the list on dismissal.
                                            this.list_focus.focus(window, cx);
                                            this.edit_syntax(p, window, cx);
                                        }
                                    });
                                },
                            ));
                    }
                    let pane = owner.clone();
                    let name = p.name.clone();
                    menu = menu.item(PopupMenuItem::new(label("project-browse-tab")).on_click(
                        move |_, _, cx| pane.update(cx, |this, cx| this.show_project(&name, cx)),
                    ));
                    let locator = owner.clone();
                    menu = menu.item(PopupMenuItem::new(label("project-locator")).on_click(
                        move |_, window, cx| {
                            locator.update(cx, |this, cx| this.locator_dialog(window, cx))
                        },
                    ));
                    menu = menu.label(p.path.display().to_string());
                    if let Some(text) = project_yaml(&p.path, p.labeled) {
                        menu = menu.item(
                            PopupMenuItem::new(format!(
                                "{}   {}",
                                label("project-yaml"),
                                text.lines().next().unwrap_or_default()
                            ))
                            .on_click(move |_, _, cx| style_clipboard::plain(text.clone(), cx)),
                        );
                    }
                }
                let manuscript = owner.clone();
                let new = owner.clone();
                let reload = owner.clone();
                let existing = owner.clone();
                menu.item(
                    PopupMenuItem::new(
                        owner
                            .read(cx)
                            .shortcuts
                            .hint("project-new", crate::policy::keymap::Action::Project),
                    )
                    .on_click(move |_, window, cx| {
                        new.update(cx, |this, cx| this.create_project(window, cx));
                    }),
                )
                .item(PopupMenuItem::new(label("project-word-start")).on_click(
                    move |_, window, cx| {
                        manuscript
                            .update(cx, |this, cx| this.create_manuscript_project(window, cx));
                    },
                ))
                .item(
                    PopupMenuItem::new(
                        owner
                            .read(cx)
                            .shortcuts
                            .hint("project-existing", crate::policy::keymap::Action::Existing),
                    )
                    .on_click(move |_, window, cx| {
                        existing.update(cx, |this, cx| this.start_project(true, window, cx));
                    }),
                )
                .item(
                    PopupMenuItem::new(label("project-reload")).on_click(move |_, _, cx| {
                        reload.update(cx, |this, cx| this.load_projects(cx));
                    }),
                )
            });
        let show_copy =
            wide && current.is_some() && !self.query.in_trash() && writing.error.is_none();
        h_flex()
            .gap_1()
            .child(button)
            .when(!compact, |bar| {
                bar.child(
                    Button::new("new-project")
                        .small()
                        .ghost()
                        .icon(IconName::Plus)
                        .when(wide && current.is_none(), |b| {
                            b.label(label("project-new-button"))
                        })
                        .disabled(!enabled)
                        .tooltip(
                            self.shortcuts
                                .hint("project-new", crate::policy::keymap::Action::Project),
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.create_project(window, cx)),
                        ),
                )
            })
            .when(show_copy, |bar| {
                bar.child(
                    Button::new("copy-to-project")
                        .small()
                        .primary()
                        .label(label("copy-citation"))
                        .tooltip(self.shortcuts.hint(
                            if manuscript {
                                "project-word-copy"
                            } else {
                                "project-copy-help"
                            },
                            crate::policy::keymap::Action::Cite,
                        ))
                        .disabled(
                            !enabled || !self.results.ready || self.results.picks.ids().is_empty(),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.list_focus.focus(window, cx);
                            this.copy_keys(true, cx);
                        })),
                )
            })
    }
}
