use super::*;

const PAGE: usize = 32;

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

fn note(event: &ResearchEvent) -> &str {
    if let ResearchAction::Screened(a) = &event.action {
        a.note()
    } else {
        ""
    }
}

impl Desk {
    fn prepare(&mut self, new: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.choices.iter().map(|p| p.0).collect();
        if new {
            self.form(Mode::Create, &["", ""], w, cx);
        } else {
            self.form(Mode::Add, &[], w, cx);
        }
    }

    fn sidebar(&self, cx: &Context<Self>) -> Div {
        let locked = !matches!(self.mode, Mode::Browse);
        let mut list = v_flex()
            .w(px(205.))
            .flex_shrink_0()
            .h_full()
            .gap_2()
            .px_3()
            .py_4()
            .border_r_1()
            .border_color(rgb(LINE))
            .bg(rgb(HOVER))
            .child(heading(t("title")))
            .child(
                button("create", t("new"), cx, |d, w, cx| d.prepare(true, w, cx))
                    .primary()
                    .disabled(locked),
            )
            .child(button("refresh", t("refresh"), cx, |d, _, cx| d.refresh(cx)).disabled(locked))
            .child(muted(format!("{}  {}", t("chosen"), self.choices.len())));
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
        list = list.child(entries).child(muted(t("separate")));
        list.child(button("close", t("close"), cx, |_, w, _| w.remove_window()).disabled(locked))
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
                button(
                    ("paper", i),
                    format!("{tag}  {title}"),
                    cx,
                    move |d, _, cx| {
                        if !d.selected.remove(&id) {
                            d.selected.insert(id);
                        }
                        cx.notify();
                    },
                )
                .disabled(already)
                .ghost()
                .justify_start(),
            );
        }
        form.child(
            h_flex()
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
                                d.run(Operation::Create(spec, d.starter, ids), cx);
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

    pub(super) fn review(&mut self, row: ResearchRow, w: &mut Window, cx: &mut Context<Self>) {
        let original = note(&row.latest).to_owned();
        self.form(Mode::Review(row), &[&original], w, cx);
    }

    fn decision(&self, row: &ResearchRow, cx: &Context<Self>) -> Div {
        let removed = row.clone();
        let report = row.latest.report;
        v_flex()
            .gap_3()
            .child(heading(row.title.clone()))
            .child(muted(report.citation_id()))
            .child(
                h_flex()
                    .gap_2()
                    .child(verdict(&row.latest.action))
                    .child(button("history", t("history"), cx, move |d, _, cx| {
                        d.run(Operation::History(report), cx)
                    })),
            )
            .child(self.input(0, "reason"))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .children(
                        [
                            ("include", Decision::Include),
                            ("hold", Decision::Hold),
                            ("exclude", Decision::Exclude),
                        ]
                        .map(|(key, value)| {
                            let latest = row.latest.clone();
                            button(key, t(key), cx, move |d, _, cx| {
                                if let Some(a) = Assessment::new(value, &d.value(0, cx)) {
                                    d.run(Operation::Screen(latest.clone(), a), cx);
                                } else {
                                    d.fail(
                                        t(if value == Decision::Exclude {
                                            "required"
                                        } else {
                                            "invalid"
                                        }),
                                        cx,
                                    );
                                }
                            })
                            .when(value == Decision::Include, |b| b.primary())
                        }),
                    )
                    .child(back(cx)),
            )
            .child(muted(t("detach-note")))
            .child(
                h_flex().child(button("detach", t("detach"), cx, move |d, w, cx| {
                    d.form(Mode::Remove(removed.clone()), &[], w, cx)
                })),
            )
    }

    fn browse(&self, book: &Book, cx: &Context<Self>) -> Div {
        let total = book.rows.len();
        let page = self.page.min(total.saturating_sub(1) / PAGE);
        let mut area = v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(heading(book.project.spec.name().to_owned()))
                    .child(muted(format!("{total} {}", t("works"))))
                    .child(
                        button("add", t("add"), cx, |d, w, cx| d.prepare(false, w, cx)).primary(),
                    )
                    .child(button("past", t("past"), cx, |d, _, cx| {
                        d.run(Operation::Past, cx)
                    })),
            )
            .child(muted(format!(
                "{} {}  /  {} {}  /  {} {}",
                book.fields.len(),
                t("fields"),
                book.views.len(),
                t("views"),
                book.cells.len(),
                t("observations")
            )))
            .child(muted(book.project.spec.objective().to_owned()));
        if total == 0 {
            return area.child(muted(t("pick")));
        }
        area = area.child(muted(t("review-hint")));
        if total > PAGE {
            area = area.child(
                h_flex()
                    .gap_2()
                    .child(
                        button("prev", "<", cx, move |d, _, cx| {
                            d.page = page.saturating_sub(1);
                            cx.notify();
                        })
                        .disabled(page == 0),
                    )
                    .child(format!("{} / {}", page + 1, total.div_ceil(PAGE)))
                    .child(
                        button("next", ">", cx, move |d, _, cx| {
                            d.page = page + 1;
                            cx.notify();
                        })
                        .disabled(page + 1 >= total.div_ceil(PAGE)),
                    ),
            );
        }
        for (i, row) in book.rows.iter().skip(page * PAGE).take(PAGE).enumerate() {
            let row = row.clone();
            area = area.child(
                h_flex()
                    .gap_2()
                    .child(div().w(px(124.)).child(verdict(&row.latest.action)))
                    .child(
                        button(("row", i), row.title.clone(), cx, move |d, w, cx| {
                            d.review(row.clone(), w, cx)
                        })
                        .justify_start()
                        .flex_1(),
                    ),
            );
        }
        area
    }

    fn main_panel(&self, cx: &Context<Self>) -> Div {
        match &self.mode {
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
            Mode::Review(row) => self.decision(row, cx),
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
            Mode::History(events) => v_flex()
                .gap_2()
                .child(heading(t("history")))
                .child(h_flex().child(back(cx)))
                .children(events.iter().rev().map(|e| {
                    v_flex()
                        .p_2()
                        .border_b_1()
                        .border_color(rgb(LINE))
                        .child(format!(
                            "#{}   {}   {}",
                            e.revision,
                            verdict(&e.action),
                            e.report.citation_id()
                        ))
                        .child(note(e).to_owned())
                })),
        }
    }
}

impl Render for Desk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut frame = h_flex()
            .size_full()
            .bg(rgb(0xffffff))
            .text_color(rgb(INK))
            .text_size(px(14.));
        if self.busy {
            return frame.justify_center().child(t("busy"));
        }
        let body = v_flex()
            .size_full()
            .min_w_0()
            .flex_1()
            .p_4()
            .gap_2()
            .when(!self.error.is_empty(), |p| {
                p.child(div().text_color(rgb(ERROR)).child(self.error.clone()))
            })
            .when(!self.data.message.is_empty(), |p| {
                p.child(
                    div()
                        .text_color(rgb(ACCENT))
                        .child(self.data.message.clone()),
                )
            })
            .child(
                div()
                    .id("research-content")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_scroll()
                    .child(self.main_panel(cx)),
            );
        frame = frame.child(self.sidebar(cx)).child(body);
        frame
    }
}
