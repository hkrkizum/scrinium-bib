//! Open the manager or format a snapshot directly from the library.
use super::{
    Catalog, Choice, LibraryView, Manager, Output, ReferenceId, catalog_dir, copy,
    detail::render_selection, document, label, writing::Reload,
};
use gpui::{Bounds, Context, Window, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_kit::component::{
    Sizable as _,
    button::Button,
    menu::{DropdownMenu as _, PopupMenuItem},
};

// Management commands have no data source. Only an explicit selection or
// batch should replace a manuscript already open in the style window.
pub(super) fn manuscript_requested(ids: &[ReferenceId], batch: bool) -> bool {
    !ids.is_empty() || batch
}

pub(super) fn key_copy_enabled(count: usize, formatted: bool) -> bool {
    count == 1 || (formatted && count > 1)
}

impl LibraryView {
    pub(super) fn style_choice(&self) -> Choice {
        let prefs = &self.prefs.library;
        self.style_session.once.clone().unwrap_or_else(|| Choice {
            id: prefs.style_id.clone(),
            title: prefs.style_title.clone(),
            revision: prefs.style_revision.clone(),
            locale: prefs.style_locale.clone(),
        })
    }

    fn style_ids(&self, detail: Option<ReferenceId>) -> Vec<ReferenceId> {
        if !self.results.ready || self.in_trash() {
            return Vec::new();
        }
        match detail {
            Some(id) if self.selected == Some(id) => vec![id],
            Some(_) => Vec::new(),
            None => self.results.picks.ids.clone(),
        }
    }

    pub(crate) fn style_menu(
        &self,
        detail: Option<ReferenceId>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = cx.entity();
        let choice = self.style_choice();
        let title = if !choice.title.is_empty() {
            &choice.title
        } else if choice.id == "http://www.zotero.org/styles/nlm-citation-sequence" {
            "NLM/Vancouver"
        } else {
            choice.id.rsplit('/').next().unwrap_or_default()
        };
        let name: String = title.chars().take(48).collect();
        Button::new(if detail.is_some() {
            "styles-from-detail"
        } else {
            "styles-from-list"
        })
        .small()
        .outline()
        .dropdown_caret(true)
        .label(label("styles-menu"))
        .dropdown_menu(move |mut menu, _, cx| {
            let main = view.read(cx);
            let enabled = !main.style_ids(detail).is_empty();
            menu = menu
                .min_w(px(243.))
                .label(name.clone())
                .label(label("styles-quick"));
            if enabled && !main.style_session.copying {
                for (key, which) in [
                    ("style-copy-citation", Output::Citation),
                    ("style-copy-bibliography", Output::Bibliography),
                ] {
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(label(key)).on_click(move |_, _, cx| {
                        view.update(cx, |this, cx| this.quick_copy(detail, which, cx))
                    }));
                }
            }
            if enabled {
                let view = view.clone();
                menu = menu.item(PopupMenuItem::new(label("styles-view")).on_click(
                    move |_, window, cx| {
                        view.update(cx, |this, cx| {
                            this.open_output(this.style_ids(detail), None, window, cx)
                        });
                    },
                ));
            }
            if detail.is_none() {
                menu = main.batch_menu(menu, &view, cx);
            }
            let view = view.clone();
            if main.style_session.once.is_some() {
                let cancel = view.clone();
                menu = menu.item(PopupMenuItem::new(label("styles-cancel-once")).on_click(
                    move |_, _, cx| {
                        cancel.update(cx, |this, cx| {
                            this.style_session.once = None;
                            cx.notify();
                        });
                    },
                ));
            }
            let manager = view.clone();
            menu = menu
                .separator()
                .item(
                    PopupMenuItem::new(label("styles-manage")).on_click(move |_, window, cx| {
                        manager.update(cx, |this, cx| this.open_style_manager(window, cx));
                    }),
                );
            if detail.is_none() {
                #[cfg(any(debug_assertions, feature = "word", test))]
                {
                    let library = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(crate::word_panel::label("heading")).on_click(
                            move |_, _, cx| {
                                library.update(cx, |this, cx| {
                                    crate::word_panel::open(&this.prefs.library, cx)
                                });
                            },
                        ),
                    );
                }
                let ids = std::rc::Rc::new(main.style_ids(None));
                menu = menu.separator().label(label("styles-keys"));
                for (key, formatted) in [("copy-key", false), ("copy-citation", true)] {
                    let view = view.clone();
                    let ids = ids.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label(key))
                            .disabled(!key_copy_enabled(ids.len(), formatted))
                            .on_click(move |_, _, cx| {
                                view.update(cx, |this, cx| {
                                    if this.results.picks.ids == *ids {
                                        this.copy_keys(formatted, cx);
                                    }
                                });
                            }),
                    );
                }
            }
            menu
        })
    }

    fn quick_copy(&mut self, detail: Option<ReferenceId>, which: Output, cx: &mut Context<Self>) {
        let ids = self.style_ids(detail);
        if ids.is_empty() || self.style_session.copying {
            return;
        }
        self.style_session.copying = true;
        let ticket = crate::style_clipboard::copies(cx).start();
        self.results.notice = Some("styles-copying");
        cx.notify();
        let generation = self.query.generation;
        let db = self.database.clone();
        let choice = self.style_choice();
        let snapshot = ids.clone();
        let selected = choice.clone();
        let job = cx.background_spawn(async move {
            let catalog = Catalog::open(catalog_dir()).map_err(|_| "styles-catalog")?;
            let rendered = render_selection(&catalog, &db, &snapshot, &selected)?;
            Ok((
                document(&rendered, which).map_err(|_| "styles-failed")?,
                !rendered.warnings.is_empty(),
            ))
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            // If the library has closed we must not overwrite the clipboard.
            let _ = view.update(cx, move |this, cx| {
                this.style_session.copying = false;
                if !crate::style_clipboard::copies(cx).current(ticket) {
                    if this.results.notice == Some("styles-copying") {
                        this.results.notice = None;
                    }
                    cx.notify();
                    return;
                }
                this.results.notice = Some(
                    if this.query.generation != generation
                        || this.style_ids(detail) != ids
                        || this.style_choice() != choice
                    {
                        "styles-changed"
                    } else {
                        match result {
                            Ok((doc, warnings)) => {
                                this.style_session.once = None;
                                copy(doc, &choice.id, false, warnings, cx)
                            }
                            Err(key) => key,
                        }
                    },
                );
                cx.notify();
            });
        })
        .detach();
    }

    /// Activate the existing manager, or open a new one with sample works.
    pub(crate) fn open_style_manager(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_output(Vec::new(), None, window, cx);
    }

    pub(super) fn open_batch(
        &mut self,
        ids: Vec<ReferenceId>,
        source: super::batch::Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_output(ids, Some(source), window, cx);
    }

    fn open_output(
        &mut self,
        ids: Vec<ReferenceId>,
        batch: Option<super::batch::Source>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.style_session.opening {
            return;
        }
        let selection = self.style_selection();
        if let Some((handle, weak)) = self.style_session.active.clone()
            && let Some(entity) = weak.upgrade()
            && handle
                .update(cx, |_, w, cx| {
                    w.activate_window();
                    if manuscript_requested(&ids, batch.is_some()) {
                        entity.update(cx, |this, cx| {
                            this.reload(
                                ids.clone(),
                                selection.clone(),
                                batch.clone(),
                                Reload::Launch,
                                w,
                                cx,
                            )
                        });
                    }
                })
                .is_ok()
        {
            return;
        }
        self.style_session.opening = true;
        let owner = cx.weak_entity();
        let main = window.window_handle();
        let db = self.database.clone();
        let choice = self.style_choice();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1240.), px(780.)),
                cx,
            ))),
            window_min_size: Some(size(px(840.), px(600.))),
            ..crate::window_options()
        };
        let opening = gpui_kit::open_window(options, cx, move |w, cx| {
            w.set_window_title(label("style-manager"));
            let view = cx.new(|cx| Manager::new(owner, main, db, choice, w, cx));
            let closing = view.downgrade();
            w.on_window_should_close(cx, move |window, cx| {
                closing
                    .upgrade()
                    .is_none_or(|view| view.update(cx, |this, cx| this.allow_close(window, cx)))
            });
            view.update(cx, |this, cx| {
                this.reload(ids, selection, batch, Reload::Launch, w, cx)
            });
            view
        });
        cx.spawn(async move |view, cx| {
            let result = opening.await;
            // Do not retain a strong reference to either window.
            let _ = view.update(cx, move |this, cx| {
                this.style_session.opening = false;
                match result {
                    Ok((window, manager)) => {
                        this.style_session.active = Some((window, manager.downgrade()))
                    }
                    Err(_) => this.results.notice = Some("styles-open"),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
