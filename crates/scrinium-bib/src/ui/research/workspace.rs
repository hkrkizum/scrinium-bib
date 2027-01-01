use super::*;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};

pub(super) fn verdict(action: &ResearchAction) -> &'static str {
    t(match action {
        ResearchAction::Joined => "unreviewed",
        ResearchAction::Removed => "removed",
        ResearchAction::Screened(assessment) => match assessment.decision() {
            Decision::Include => "include",
            Decision::Exclude => "exclude",
            Decision::Hold => "hold",
        },
    })
}

pub(super) fn note(event: &ResearchEvent) -> &str {
    if let ResearchAction::Screened(a) = &event.action {
        a.note()
    } else {
        ""
    }
}

impl Desk {
    pub(super) fn prepare(&mut self, new: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.choices.iter().map(|p| p.0).collect();
        if new {
            self.form(Mode::Create, &["", ""], w, cx);
        } else {
            self.form(Mode::Add, &[], w, cx);
        }
    }

    fn project_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let desk = cx.entity();
        Button::new("research-projects")
            .small()
            .outline()
            .label(t("title"))
            .disabled(self.data.projects.is_empty())
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, cx| {
                let view = desk.read(cx);
                menu = menu
                    .min_w(px(220.))
                    .max_w(px(380.))
                    .max_h(px(360.))
                    .scrollable(true);
                for project in &view.data.projects {
                    let id = project.id;
                    let owner = desk.clone();
                    menu = menu.item(
                        PopupMenuItem::new(project.spec.name().to_owned())
                            .checked(view.project() == Some(id))
                            .on_click(move |_, _, cx| {
                                owner.update(cx, |d, cx| {
                                    if !d.busy && matches!(d.mode, Mode::Browse) {
                                        d.request(Some(id), Operation::Select, cx);
                                    }
                                })
                            }),
                    );
                }
                menu
            })
    }

    fn navigation(&self, compact: bool, cx: &Context<Self>) -> Div {
        let locked = !matches!(self.mode, Mode::Browse);
        let mut list = if compact {
            h_flex()
                .w_full()
                .flex_wrap()
                .gap_1()
                .px_2()
                .py_1()
                .border_b_1()
                .child(self.project_menu(cx))
        } else {
            v_flex()
                .w(px(205.))
                .h_full()
                .gap_2()
                .px_3()
                .py_4()
                .border_r_1()
                .child(heading(t("title")))
        }
        .flex_shrink_0()
        .border_color(rgb(LINE))
        .bg(rgb(HOVER))
        .child(
            button("create", t("new"), cx, |d, w, cx| d.prepare(true, w, cx))
                .primary()
                .disabled(locked),
        )
        .child(button("refresh", t("refresh"), cx, |d, _, cx| d.refresh(cx)).disabled(locked))
        .child(muted(format!("{}  {}", t("chosen"), self.choices.len())));
        if !compact {
            let mut entries = v_flex()
                .id("projects")
                .flex_1()
                .min_h_0()
                .gap_1()
                .overflow_y_scroll();
            for (i, p) in self.data.projects.iter().enumerate() {
                let id = p.id;
                entries = entries.child(
                    button(
                        ("project", i),
                        p.spec.name().to_owned(),
                        cx,
                        move |d, _, cx| d.request(Some(id), Operation::Select, cx),
                    )
                    .ghost()
                    .w_full()
                    .flex_shrink_0()
                    .disabled(locked)
                    .when(self.project() == Some(id), |b| {
                        b.bg(rgb(TINT)).text_color(rgb(ACCENT))
                    }),
                );
            }
            list = list.child(entries);
        }
        list = list
            .child(
                button("atlas-open", t("atlas-open"), cx, |d, _, cx| {
                    d.switch_analysis(Some(ViewKind::Gallery), cx)
                })
                .disabled(locked || self.project().is_none()),
            )
            .child(button("find", t("find"), cx, |d, w, cx| d.lookup(w, cx)).disabled(locked))
            .when(!compact, |list| list.child(muted(t("separate"))));
        list.child(
            button("close", t("close"), cx, |_, w, cx| {
                crate::ui::dock::close(w, cx)
            })
            .disabled(locked),
        )
    }

    fn enrollment(&self, new: bool, cx: &Context<Self>) -> Div {
        let mut form = v_flex()
            .gap_3()
            .child(heading(t(if new { "new" } else { "add" })));
        if new {
            let (fields, _) = STARTERS[self.starter].definitions();
            form = form
                .child(self.input(0, "name"))
                .child(self.input(1, "objective"))
                .child(muted(t("starter")))
                .child(
                    h_flex()
                        .gap_1()
                        .flex_wrap()
                        .children(STARTERS.iter().enumerate().map(|(i, starter)| {
                            button(("starter", i), t(starter.name), cx, move |d, _, cx| {
                                d.starter = i;
                                cx.notify();
                            })
                            .when(i == self.starter, |b| b.primary())
                        })),
                )
                .child(muted(
                    fields
                        .iter()
                        .map(|s| s.name.as_str())
                        .collect::<Vec<_>>()
                        .join("  /  "),
                ));
        }
        let mut count = 0;
        let enrolled: BTreeSet<_> = self
            .data
            .book
            .iter()
            .filter(|_| !new)
            .flat_map(|book| book.rows.iter().map(|r| r.latest.report))
            .collect();
        let mut items = v_flex().gap_1();
        for (i, (id, title)) in self.choices.iter().enumerate() {
            let id = *id;
            let already = enrolled.contains(&id);
            let checked = self.selected.contains(&id);
            if checked && !already {
                count += 1;
            }
            let tag = if already {
                t("existing")
            } else if checked {
                "[x]"
            } else {
                "[ ]"
            };
            items = items.child(
                div()
                    .id(("paper", i))
                    .w_full()
                    .h(px(24.))
                    .px_2()
                    .rounded_md()
                    .truncate()
                    .child(format!("{tag}  {title}"))
                    .when(already, |row| row.text_color(rgb(MUTED)))
                    .when(!already, |row| {
                        row.cursor_pointer()
                            .hover(|s| s.bg(rgb(HOVER)))
                            .on_click(cx.listener(move |d, _, _, cx| {
                                if !d.selected.remove(&id) {
                                    d.selected.insert(id);
                                }
                                cx.notify();
                            }))
                    }),
            );
        }
        form.child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .child(
                    button(
                        "save-project",
                        t(if new { "create" } else { "add" }),
                        cx,
                        move |d, _, cx| {
                            let ids = d.selected.iter().copied().collect();
                            if !new {
                                return d.run(Operation::Add(ids), cx);
                            }
                            if let Some(spec) = ProjectSpec::new(&d.value(0, cx), &d.value(1, cx)) {
                                d.run(
                                    Operation::Create(spec, STARTERS[d.starter].definitions(), ids),
                                    cx,
                                );
                            } else {
                                d.fail(t("invalid"), cx);
                            }
                        },
                    )
                    .primary()
                    .disabled(!new && count == 0),
                )
                .child(back(cx))
                .child(muted(format!(
                    "{} {count}  /  {}",
                    t("adding"),
                    self.choices.len()
                ))),
        )
        .child(muted(t("pick")))
        .child(items)
    }

    fn main_panel(&self, cx: &Context<Self>) -> Div {
        match &self.mode {
            Mode::Assign(draft) => draft.render(self, cx),
            Mode::Find => self.finder(cx),
            Mode::Models(panel) => panel.render(self, cx),
            Mode::Fields => self.fields(cx),
            Mode::Definition(draft) => self.definition(draft, cx),
            Mode::Value(edit) => self.value_form(edit, cx),
            Mode::Layout(editor) => self.layout_editor(editor, cx),
            Mode::DeleteView(view) => {
                let previous = view.as_ref().clone();
                v_flex()
                    .gap_3()
                    .child(heading(previous.spec.name.clone()))
                    .child(muted(t("keep-data")))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                button("delete", t("delete-view"), cx, move |d, _, cx| {
                                    d.run(Operation::DeleteView(previous.clone()), cx)
                                })
                                .danger(),
                            )
                            .child(back(cx)),
                    )
            }
            Mode::Browse => {
                if let Some(book) = &self.data.book {
                    self.browse(book, cx)
                } else {
                    v_flex()
                        .gap_3()
                        .child(heading(t("start")))
                        .child(muted(t("pick")))
                        .child(
                            h_flex().child(
                                button("first", t("new"), cx, |d, w, cx| d.prepare(true, w, cx))
                                    .primary(),
                            ),
                        )
                }
            }
            Mode::Add | Mode::Create => self.enrollment(matches!(self.mode, Mode::Create), cx),
            Mode::Review(panel) => panel.render(self, cx),
            Mode::Batches(index, page) => self.batches(*index, *page, cx),
            Mode::Batch(draft) => draft.render(self, cx),
            Mode::Dashboard(dash) => self.dashboard(dash, cx),
            Mode::Appraisal(panel) => panel.render(self, cx),
            Mode::Remove(row) => {
                let event = row.latest.clone();
                v_flex()
                    .gap_3()
                    .child(heading(row.title.clone()))
                    .child(muted(t("detach-note")))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                button("confirm", t("detach"), cx, move |d, _, cx| {
                                    d.run(Operation::Remove(event.clone()), cx)
                                })
                                .danger(),
                            )
                            .child(back(cx)),
                    )
            }
            Mode::Past(entries) => v_flex()
                .gap_2()
                .child(heading(t("past")))
                .child(muted(t("retained")))
                .child(h_flex().child(back(cx)))
                .when(entries.is_empty(), |v| v.child(t("none")))
                .children(entries.iter().enumerate().map(|(i, &id)| {
                    button(("former", i), id.citation_id(), cx, move |d, _, cx| {
                        d.run(Operation::History(id), cx)
                    })
                })),
            Mode::History(events) => self.review_trail(events, cx),
        }
    }
}

pub(super) fn tools(cx: &Context<Desk>) -> Div {
    h_flex()
        .gap_1()
        .flex_wrap()
        .child(button("screening", t("screening"), cx, |d, w, cx| {
            d.start_screen(w, cx)
        }))
        .child(button("sources", t("log-title"), cx, |d, _, cx| {
            d.open_batches(cx)
        }))
        .child(button("dashboard", t("dashboard"), cx, |d, _, cx| {
            d.open_dashboard(cx)
        }))
}

impl Render for Desk {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = h_flex()
            .size_full()
            .bg(rgb(0xffffff))
            .text_color(rgb(INK))
            .text_size(px(14.));
        if self.busy {
            return frame.justify_center().child(t("busy"));
        }
        let (origin, width) = crate::ui::dock::pane_bounds(w, cx.entity_id(), cx);
        let pane = ResearchPane {
            origin: origin.into(),
            width: width.into(),
        };
        if let Some(reading) = &self.reading {
            return frame.child(reading.render(self, pane, cx));
        }
        let body = v_flex()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex_1()
            .p_4()
            .gap_2()
            .child(
                div()
                    .id(if matches!(self.mode, Mode::Browse) {
                        "research-content"
                    } else {
                        "research-form"
                    })
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_scroll()
                    .child(self.main_panel(cx)),
            )
            .when(!self.error.is_empty(), |p| {
                p.child(div().text_color(rgb(ERROR)).child(self.error.clone()))
            })
            .when(!self.data.message.is_empty(), |p| {
                p.child(
                    div()
                        .text_color(rgb(ACCENT))
                        .child(self.data.message.clone()),
                )
            });
        frame
            .when(pane.compact(), |frame| frame.flex_col())
            .when(
                !pane.compact() || matches!(self.mode, Mode::Browse),
                |frame| frame.child(self.navigation(pane.compact(), cx)),
            )
            .child(body)
    }
}
