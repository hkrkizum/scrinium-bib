//! The writing destination is scoped to the library and independent of search.
mod check;
mod dialog;
mod panel;
pub(crate) mod record;
mod repair;
#[cfg(test)]
mod tests;

use crate::{
    LibraryView, ReferenceId, style_clipboard,
    styles::{projects as store, suggest_path, text::label},
    worker::Command,
};
use gpui::{Context, Window, prelude::*, px};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        notification::Notification,
    },
};
use reference_citation::quarto::Format;
use std::path::{Path, PathBuf};

/// Use a sibling file in the usual case. Quoted JSON strings are valid YAML
/// scalars even for filenames starting with a YAML directive or containing '#'.
fn yaml(path: &Path) -> Option<String> {
    let suffix = path.extension()?;
    if !suffix.eq_ignore_ascii_case("json") && !suffix.eq_ignore_ascii_case("bib") {
        return None;
    }
    let name = path.file_name()?.to_str()?;
    let value = if name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        name.to_string()
    } else {
        serde_json::to_string(name).ok()?
    };
    Some(format!("bibliography: {value}"))
}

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
    catalog: store::Catalog,
    error: Option<&'static str>,
    changing: bool,
    pending: usize,
    showing: Option<String>,
    review: Option<(store::Review, Option<Submission>)>,
    waiting: Vec<String>,
    stale: Vec<String>,
    check_keys: Option<gpui::Task<()>>,
    message: Option<&'static str>,
    page: usize,
}

/// A context menu can target a row outside the current selection.
pub(super) struct ProjectCopy {
    db: PathBuf,
    target: String,
    ids: Vec<ReferenceId>,
    selection: Vec<ReferenceId>,
    generation: u64,
    ticket: style_clipboard::Ticket,
    locator: Option<String>,
}

impl ProjectCopy {
    pub(super) fn publish(&self) -> Result<store::Published, &'static str> {
        match self.locator.as_deref() {
            Some(page) => store::publish_with(&self.db, &self.target, &self.ids, Some(page)),
            None => store::publish(&self.db, &self.target, &self.ids),
        }
    }

    fn current(
        &self,
        copies: &style_clipboard::Copies,
        generation: u64,
        selection: &[ReferenceId],
        target: Option<&str>,
    ) -> bool {
        copies.current(self.ticket)
            && self.generation == generation
            && self.selection == selection
            && target == Some(self.target.as_str())
    }
}

impl Writing {
    pub(crate) fn busy(&self) -> bool {
        self.changing || self.pending > 0
    }

    fn accept(&mut self, catalog: store::Catalog) {
        self.review = None;
        self.message = None;
        self.stale.clear();
        self.check_keys = None;
        self.catalog = catalog;
        self.error = None;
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
        self.change_project(None, true, cx);
    }

    fn change_project(&mut self, name: Option<String>, reload: bool, cx: &mut Context<Self>) {
        if self.writing.busy() {
            return;
        }
        self.writing.changing = true;
        let db = self.database.clone();
        let job = cx.background_spawn(async move {
            if reload {
                store::load(&db)
            } else {
                store::select(&db, name.as_deref())
            }
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            // A closed library must not apply the result to the next library.
            let _ = view.update(cx, |this, cx| {
                this.writing.changing = false;
                match result {
                    Ok(catalog) => {
                        this.writing.accept(catalog);
                        if !reload {
                            this.results.notice = Some("project-switched");
                        }
                    }
                    Err(key) => {
                        this.writing.error = Some(key);
                        this.results.notice = Some(key);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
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
        let request = ProjectCopy {
            db: self.database.clone(),
            target,
            ids,
            locator,
            selection: self.results.picks.ids.clone(),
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
                &self.results.picks.ids,
                self.writing.catalog.active.as_deref(),
            );
        match result {
            Ok(output) => {
                self.writing.waiting.retain(|name| name != &request.target);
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
                    let message = if output.added == 0 {
                        format!("{}  {}", request.target, label(key))
                    } else {
                        format!(
                            "{}  {}{}  {}",
                            request.target,
                            output.added,
                            label("count"),
                            label(key)
                        )
                    };
                    // A burst of copies must not cover the project controls.
                    window
                        .push_notification(Notification::success(message).id::<ProjectCopy>(), cx);
                }
            }
            Err(key) if current => {
                self.results.notice = Some(key);
                window.push_notification(Notification::warning(label(key)), cx);
            }
            // Obsolete feedback must not replace a newer action's notice.
            Err(_) => {}
        }
        cx.notify();
    }

    pub(super) fn project_menu(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let owner = cx.entity();
        let writing = &self.writing;
        let compact = window.viewport_size().width < px(1250.);
        let wide = window.viewport_size().width >= px(1400.);
        let narrow = Self::narrow(window);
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
            .label(caption)
            .tooltip(hint)
            .dropdown_caret(true)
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
                    if let Some(text) = yaml(&p.path) {
                        menu = menu.item(
                            PopupMenuItem::new(format!("{}   {text}", label("project-yaml")))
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
                            .hint("project-new", crate::commands::Action::Project),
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
                            .hint("project-existing", crate::commands::Action::Existing),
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
        let show_copy = wide && current.is_some() && !self.in_trash() && writing.error.is_none();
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
                                .hint("project-new", crate::commands::Action::Project),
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
                            crate::commands::Action::Cite,
                        ))
                        .disabled(
                            !enabled || !self.results.ready || self.results.picks.ids.is_empty(),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.list_focus.focus(window, cx);
                            this.copy_keys(true, cx);
                        })),
                )
            })
    }
}

fn page_locator(page: &str) -> Option<String> {
    let page = page.trim();
    if reference_word_docx::draft::valid_locator(page) {
        return Some(page.to_string());
    }
    let mut pages = page.split(['-', '\u{2013}']);
    let first = pages.next()?.trim().parse::<u32>().ok()?;
    if first == 0 {
        return None;
    }
    let locator = if let Some(last) = pages.next() {
        let last = last.trim().parse::<u32>().ok()?;
        if last < first || pages.next().is_some() {
            return None;
        }
        format!("pp. {first}-{last}")
    } else {
        format!("p. {first}")
    };
    Some(locator)
}
