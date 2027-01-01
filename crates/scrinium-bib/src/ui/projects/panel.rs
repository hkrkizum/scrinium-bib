//! Browsing a bibliography never changes the destination for citation copies.
mod phase;
use super::*;
use crate::ui::theme::{ACCENT, ERROR, TINT, rgb};
use gpui::{Div, div};
use gpui_kit::component::v_flex;

const PAGE: usize = 30;

pub(super) enum Action {
    Preview(store::Change),
    Write(Box<store::Review>),
    Set(store::Setting),
}
enum Update {
    Review(Box<store::Review>),
    Saved(store::Catalog, Option<&'static str>),
}

impl Writing {
    pub(super) fn displayed(&self) -> Option<&store::Project> {
        let name = self.showing.as_ref()?;
        self.catalog.projects.iter().find(|p| &p.name == name)
    }
}

pub(super) fn button(key: &'static str) -> Button {
    Button::new(key).small().outline().label(label(key))
}

impl LibraryView {
    pub(crate) fn project_sidebar(&self, cx: &Context<Self>) -> Div {
        let group = self.writing.section;
        let section = v_flex().gap_1().flex_none().child(
            h_flex()
                .justify_between()
                .child(
                    group
                        .header("project-side", label("project-side"))
                        .flex_1()
                        .when(
                            !group.is_open() && self.writing.displayed().is_some(),
                            |b| b.bg(rgb(TINT)).text_color(rgb(ACCENT)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.writing.section.toggle();
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("side-new-project")
                        .small()
                        .ghost()
                        .icon(IconName::Plus)
                        .tooltip(
                            self.shortcuts
                                .hint("project-new", crate::policy::keymap::Action::Project),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.writing.section.open();
                            this.create_project(window, cx);
                            cx.notify();
                        })),
                ),
        );
        if !group.is_open() {
            return section;
        }
        section.children(
            self.writing
                .catalog
                .projects
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let name = p.name.clone();
                    let status = if self.writing.waiting.contains(&name)
                        || self.writing.catalog.waiting(&name)
                    {
                        label("project-pending")
                    } else {
                        ""
                    };
                    let caption = format!("{} ({}) {status}", name, p.count());
                    h_flex()
                        .id(("side-project", i))
                        .w_full()
                        .rounded_md()
                        .p_1()
                        .cursor_pointer()
                        .gap_1()
                        .hover(|r| r.text_color(rgb(ACCENT)))
                        .when(self.writing.showing.as_ref() == Some(&name), |r| {
                            r.bg(rgb(TINT))
                        })
                        .child(IconName::BookOpen)
                        .child(div().min_w_0().flex_1().truncate().child(caption))
                        .on_click(cx.listener(move |this, _, _, cx| this.show_project(&name, cx)))
                }),
        )
    }

    pub(super) fn show_project(&mut self, name: &str, cx: &mut Context<Self>) {
        crate::ui::dock::activate(cx.entity_id(), cx);
        self.writing.showing = Some(name.to_owned());
        self.writing.review = None;
        self.writing.message = None;
        self.writing.page = 0;
        self.check_project_keys(cx);
        self.reveal_inspector(cx);
        cx.notify();
    }

    fn check_project_keys(&mut self, cx: &mut Context<Self>) {
        self.writing.stale.clear();
        self.writing.check_keys = None;
        let Some(project) = self
            .writing
            .displayed()
            .filter(|p| !p.ids.is_empty())
            .cloned()
        else {
            return;
        };
        let db = self.database.clone();
        self.writing.check_keys = Some(cx.spawn(async move |view, cx| {
            let found = cx
                .background_spawn(async move { project.stale_keys(&db) })
                .await;
            // Closing the tab cancels this check. A closed view needs no result.
            let _ = view.update(cx, |this, cx| {
                match found {
                    Ok(keys) => this.writing.stale = keys,
                    Err(key) if this.writing.message.is_none() => this.writing.message = Some(key),
                    Err(_) => {}
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn close_project_tab(&mut self) {
        self.writing.check_keys = None;
        self.writing.stale.clear();
        self.writing.showing = None;
        self.writing.review = None;
    }

    pub(crate) fn project_tab(&self, cx: &Context<Self>) -> Option<Button> {
        let p = self
            .writing
            .catalog
            .active()
            .or_else(|| self.writing.catalog.projects.first())?;
        let name = p.name.clone();
        Some(
            button("project-tab")
                .on_click(cx.listener(move |this, _, _, cx| this.show_project(&name, cx))),
        )
    }

    pub(crate) fn project_edited(&mut self, id: ReferenceId, cx: &mut Context<Self>) {
        if !self
            .writing
            .catalog
            .projects
            .iter()
            .any(|p| p.ids.contains(&id))
        {
            return;
        }
        let db = self.database.clone();
        let job = cx.background_spawn(async move { store::after_edit(&db, id) });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            // A closed window cannot present an update notice.
            let _ = view.update(cx, |this, cx| {
                match result {
                    Ok((_, waiting)) => {
                        this.writing.waiting.retain(|name| {
                            !this
                                .writing
                                .catalog
                                .projects
                                .iter()
                                .any(|p| p.name == *name && p.ids.contains(&id))
                        });
                        if !waiting.is_empty() {
                            this.results.notice = Some("project-pending");
                        }
                        this.writing.waiting.extend(waiting);
                    }
                    Err(key) => this.results.notice = Some(key),
                }
                this.load_projects(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn action_on_project(&mut self, action: Action, cx: &mut Context<Self>) {
        self.update_project(action, None, cx);
    }

    fn update_project(
        &mut self,
        action: Action,
        returning: Option<(gpui::AnyWindowHandle, Submission)>,
        cx: &mut Context<Self>,
    ) {
        if self.writing.busy() {
            return;
        }
        let Some(p) = self.writing.displayed().cloned() else {
            return;
        };
        let name = p.name.clone();
        let db = self.database.clone();
        let origin = db.clone();
        let target = p.path.clone();
        let settings = matches!(action, Action::Set(_));
        let manuscript = p.is_manuscript();
        self.writing.changing = true;
        self.writing.message = None;
        let job = cx.background_spawn(async move {
            match action {
                Action::Preview(change) => store::preview(&db, &p, change)
                    .map(Box::new)
                    .map(Update::Review),
                Action::Write(review) => {
                    let catalog = store::apply(&db, &review)?;
                    let status = review.repair_inputs().map(|files| {
                        catalog
                            .projects
                            .iter()
                            .find(|entry| entry.name == p.name)
                            .map_or("repair36-incomplete", |entry| {
                                repair::recheck(&db, entry, &files)
                            })
                    });
                    Ok(Update::Saved(catalog, status))
                }
                Action::Set(setting) => {
                    store::configure(&db, &p, setting).map(|catalog| Update::Saved(catalog, None))
                }
            }
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            // A successful write still stands if the window or inputs went away.
            let repaired = matches!(&result, Ok(Update::Saved(_, Some(_))));
            let _ = view.update(cx, |this, cx| {
                if this.database != origin {
                    return;
                }
                let w = &mut this.writing;
                w.changing = false;
                let visible = w.showing.as_ref() == Some(&name);
                w.review = None;
                match result {
                    Ok(Update::Review(review)) if visible => {
                        if review.changed() {
                            w.review = Some((*review, None));
                        } else {
                            w.message = Some(if manuscript {
                                "project-word-unchanged"
                            } else {
                                "project-unchanged"
                            });
                            w.waiting.retain(|n| n != &name);
                        }
                    }
                    Ok(Update::Saved(catalog, status)) => {
                        w.accept(catalog);
                        if !settings {
                            w.waiting.retain(|n| n != &name);
                            this.results.notice = status.or(Some(if manuscript {
                                "project-word-applied"
                            } else {
                                "project-applied"
                            }));
                            if visible && status == Some("repair36-incomplete") {
                                w.message = status;
                            }
                        }
                    }
                    Err(key) => {
                        if visible {
                            w.message = Some(key);
                        }
                        this.results.notice = Some(key);
                    }
                    Ok(Update::Review(_)) => {}
                }
                if visible && w.review.is_none() {
                    this.check_project_keys(cx);
                }
                cx.notify();
            });
            if repaired && let Some((handle, inputs)) = returning {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = view.update(cx, |owner, cx| {
                        if owner.database == origin
                            && let Some(p) = owner.writing.displayed()
                            && p.name == name
                            && p.path == target
                        {
                            owner.open_submission(p.clone(), Some(inputs), window, cx);
                        }
                    });
                });
            }
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn project_panel(&self, cx: &Context<Self>) -> Option<Div> {
        let w = &self.writing;
        let p = w.displayed()?;
        let mut panel = v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .text_size(px(13.))
            .p_3()
            .gap_2()
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        button("project-detail").on_click(cx.listener(|this, _, _, cx| {
                            this.close_project_tab();
                            cx.notify();
                        })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(ACCENT))
                            .child(p.name.clone()),
                    ),
            );
        let active = w.catalog.active.as_ref() == Some(&p.name);
        let busy = w.busy() || self.unavailable;
        let frozen = p.stage == store::Stage::Archived;
        let manuscript = p.is_manuscript();
        let mut body = v_flex()
            .id("project-contents")
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(div().truncate().child(p.path.display().to_string()))
            .child(
                h_flex()
                    .gap_2()
                    .child(format!(
                        "{}   {}{}",
                        p.format.label(),
                        p.count(),
                        label("count")
                    ))
                    .child(
                        button(if active {
                            "project-here"
                        } else {
                            "project-use"
                        })
                        .disabled(active || busy)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.change_project(this.writing.showing.clone(), false, cx)
                        })),
                    ),
            );
        if let Some((review, _)) = &w.review {
            let before = review.before.all_keys();
            let removed = before
                .iter()
                .filter(|k| !review.keys.contains(k))
                .cloned()
                .collect::<Vec<_>>();
            let added = review
                .keys
                .iter()
                .filter(|k| !before.contains(k))
                .cloned()
                .collect::<Vec<_>>();
            body = body
                .child(label(if manuscript {
                    "project-word-diff"
                } else {
                    "project-diff"
                }))
                .children(
                    review
                        .decisions()
                        .into_iter()
                        .map(|line| div().flex_none().child(line)),
                )
                .when(!removed.is_empty(), |d| {
                    d.child(label("project-confirm-remove"))
                        .child(format!("- {}", removed.join(", ")))
                })
                .when(!added.is_empty(), |d| {
                    d.child(format!("+ {}", added.join(", ")))
                })
                .child(label(if manuscript {
                    "project-word-excerpt"
                } else {
                    "project-excerpt"
                }))
                .child(
                    div()
                        .text_color(rgb(ERROR))
                        .child(format!("- {}", review.old_text)),
                )
                .child(
                    div()
                        .text_color(rgb(ACCENT))
                        .child(format!("+ {}", review.new_text)),
                );
            panel = panel.child(body).child(
                h_flex()
                    .gap_2()
                    .child(
                        button(if manuscript {
                            "project-word-apply"
                        } else {
                            "project-apply"
                        })
                        .primary()
                        .disabled(busy || frozen)
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some((review, inputs)) = this.writing.review.take() {
                                let returning = inputs.map(|s| (window.window_handle(), s));
                                this.update_project(Action::Write(Box::new(review)), returning, cx);
                            }
                        })),
                    )
                    .child(button("cancel").disabled(busy).on_click(cx.listener(
                        |this, _, window, cx| {
                            if let Some((review, Some(inputs))) = this.writing.review.take() {
                                this.open_submission(review.before, Some(inputs), window, cx);
                            }
                            cx.notify();
                        },
                    ))),
            );
            return Some(panel);
        }
        body = if manuscript {
            body.child(
                button("project-word-open")
                    .primary()
                    .disabled(busy || !active)
                    .on_click(cx.listener(|this, _, _, cx| this.open_word_manuscript(cx))),
            )
            .child(
                button("project-syntax-edit")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(p) = this.writing.displayed() {
                            this.edit_syntax(p, window, cx);
                        }
                    })),
            )
            .when(!active, |d| d.child(label("project-word-active")))
        } else {
            body.child(
                button("manuscript-check")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(p) = this.writing.displayed() {
                            this.check_manuscript(p, window, cx);
                        }
                    })),
            )
        };
        body = body.child(
            button("repair-title")
                .disabled(busy || frozen)
                .on_click(cx.listener(|this, _, window, cx| this.inspect_citations(window, cx))),
        );
        body = body.child(self.record_button(p, busy, cx));
        let enabled = p.auto;
        let labeled = p.labeled;
        body = body
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        button("project-add-selection")
                            .disabled(
                                busy || frozen
                                    || self.query.in_trash()
                                    || !self.results.ready
                                    || self.results.picks.ids().is_empty(),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.action_on_project(
                                    Action::Preview(store::Change::Add(
                                        this.results.picks.ids().to_vec(),
                                    )),
                                    cx,
                                )
                            })),
                    )
                    .when(!manuscript, |row| {
                        row.child(
                            button("project-check-diff")
                                .disabled(busy || frozen)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.action_on_project(
                                        Action::Preview(store::Change::Refresh),
                                        cx,
                                    )
                                })),
                        )
                    }),
            )
            .when(!manuscript, |d| {
                d.child(
                    button(if enabled {
                        "project-auto-on"
                    } else {
                        "project-auto-off"
                    })
                    .disabled(busy || p.stage != store::Stage::Writing)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_on_project(Action::Set(store::Setting::Auto(!enabled)), cx)
                    })),
                )
                .child(self.phase_button(p, busy, cx))
                .child(
                    button(if labeled {
                        "project-labels-on"
                    } else {
                        "project-labels-off"
                    })
                    .disabled(busy || p.stage != store::Stage::Writing)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_on_project(Action::Set(store::Setting::Labeled(!labeled)), cx)
                    })),
                )
                .when(labeled, |d| d.child(label("project-labels-setup")))
            })
            .when(w.catalog.waiting(&p.name), |d| {
                d.child(label("repair36-waiting"))
            })
            .when(!frozen && w.waiting.contains(&p.name), |d| {
                d.child(label("project-pending"))
            })
            .when_some(w.message, |d, key| {
                d.child(div().text_color(rgb(ERROR)).child(label(key)))
            })
            .when(!w.stale.is_empty(), |d| {
                d.child(div().flex_none().text_color(rgb(ERROR)).child(format!(
                    "{} ({}): {}",
                    label("project-stale-keys"),
                    w.stale.len(),
                    w.stale.join(", ")
                )))
            })
            .when(p.count() == 0, |d| d.child(label("project-empty")));
        let page = w.page.min(p.count().saturating_sub(1) / PAGE);
        let pages = p.count().div_ceil(PAGE);
        if pages > 1 {
            body = body.child(
                h_flex()
                    .gap_2()
                    .child(
                        button("project-prev")
                            .disabled(page == 0)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.writing.page = page.saturating_sub(1);
                                cx.notify();
                            })),
                    )
                    .child(format!("{}/{pages}", page + 1))
                    .child(button("project-next").disabled(page + 1 >= pages).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.writing.page = page + 1;
                            cx.notify();
                        }),
                    )),
            );
        }
        Some(
            panel.child(
                body.children(
                    p.all_keys()
                        .iter()
                        .enumerate()
                        .skip(page * PAGE)
                        .take(PAGE)
                        .map(|(i, key)| {
                            let id = i
                                .checked_sub(p.count() - p.ids.len())
                                .and_then(|n| p.ids.get(n))
                                .copied();
                            let key = key.clone();
                            let remove = key.clone();
                            let editable = reference_domain::citation_token(&key).is_some()
                                && id.is_some()
                                && (manuscript || labeled);
                            let edit_key = key.clone();
                            let display = p
                                .labels
                                .get(&key)
                                .filter(|label| !label.is_empty())
                                .map_or_else(|| key.clone(), |label| format!("{label}  {key}"));
                            h_flex()
                                .gap_1()
                                .flex_none()
                                .child(div().min_w_0().flex_1().truncate().child(display))
                                .when(editable, |row| {
                                    row.child(
                                        Button::new(("project-label", i))
                                            .small()
                                            .ghost()
                                            .icon(IconName::Pencil)
                                            .disabled(busy || p.stage != store::Stage::Writing)
                                            .tooltip(label("project-label-edit"))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.project_label_dialog(
                                                    edit_key.clone(),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                })
                                .child(
                                    Button::new(("project-copy", i))
                                        .small()
                                        .ghost()
                                        .icon(IconName::Copy)
                                        .tooltip(label("project-copy-key"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.copy_registered(&key, cx)
                                        })),
                                )
                                .when(id.is_none(), |r| r.child(label("project-original")))
                                .when_some(id, |r, id| {
                                    r.child(
                                        Button::new(("project-find", i))
                                            .small()
                                            .ghost()
                                            .icon(IconName::Search)
                                            .tooltip(label("project-find"))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if let Some(rank) = this.results.rank(id)
                                                    && !this.query.in_trash()
                                                {
                                                    this.close_project_tab();
                                                    this.select_row(rank, false, false, window, cx);
                                                } else {
                                                    this.writing.message = Some("project-outside");
                                                    cx.notify();
                                                }
                                            })),
                                    )
                                    .child(
                                        Button::new(("project-remove", i))
                                            .small()
                                            .ghost()
                                            .icon(IconName::Minus)
                                            .tooltip(label("project-remove"))
                                            .disabled(busy || frozen)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.action_on_project(
                                                    Action::Preview(if manuscript {
                                                        store::Change::RemoveKey(remove.clone())
                                                    } else {
                                                        store::Change::Remove(id)
                                                    }),
                                                    cx,
                                                )
                                            })),
                                    )
                                })
                        }),
                ),
            ),
        )
    }

    fn copy_registered(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(p) = self.writing.displayed().cloned() else {
            return;
        };
        let db = self.database.clone();
        let key = key.to_owned();
        let ticket = style_clipboard::copies(cx).start();
        let job = cx.background_spawn(async move {
            let result = store::load(&db).and_then(|catalog| {
                if !catalog.projects.contains(&p) {
                    return Err("project-changed");
                }
                p.verify_registered(&db, &key)?;
                p.citation_for(&db, &[key], None)
            });
            (p, result)
        });
        cx.spawn(async move |view, cx| {
            let (p, result) = job.await;
            // Ignore stale clipboard requests after closing the view.
            let _ = view.update(cx, |this, cx| {
                if !style_clipboard::copies(cx).current(ticket)
                    || this.writing.displayed() != Some(&p)
                {
                    return;
                }
                match result {
                    Ok(text) => {
                        style_clipboard::plain(text, cx);
                        this.results.notice = Some("project-again");
                    }
                    Err(key) => this.writing.message = Some(key),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
