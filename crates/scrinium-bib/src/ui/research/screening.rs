//! A review panel always represents one immutable version of the first decision.
use super::workspace::{note, verdict};
use super::*;
use reference_domain::review::{FullAssessment, FullDecision, FullEvent};
use time::OffsetDateTime;

pub(super) fn timestamp(seconds: i64) -> String {
    OffsetDateTime::from_unix_timestamp(seconds).map_or_else(
        |_| seconds.to_string(),
        |d| {
            format!(
                "{} {:02}:{:02}:{:02} UTC",
                d.date(),
                d.hour(),
                d.minute(),
                d.second()
            )
        },
    )
}

fn passed(row: &ResearchRow) -> bool {
    matches!(&row.latest.action, ResearchAction::Screened(a) if a.decision()==Decision::Include)
}

fn full_label(decision: FullDecision) -> &'static str {
    t(match decision {
        FullDecision::Include => "include",
        FullDecision::Exclude => "exclude",
        FullDecision::Hold => "hold",
        FullDecision::Unavailable => "s-unavailable",
    })
}

pub(super) struct Panel {
    row: ResearchRow,
    current: Option<FullEvent>,
    full: bool,
    queue: bool,
    summary: String,
}

impl Panel {
    fn initial(&self) -> Vec<&str> {
        if !self.full {
            vec![note(&self.row.latest)]
        } else if let Some(event) = &self.current {
            vec![&event.value.reason, &event.value.note, &event.value.study]
        } else {
            vec!["", "", ""]
        }
    }
    pub(super) fn changed(&self, d: &Desk, cx: &App) -> bool {
        self.initial()
            .iter()
            .enumerate()
            .any(|(i, &v)| d.value(i, cx) != v)
    }
}

pub(super) fn next(
    rows: &[ResearchRow],
    book: &Book,
    current: Option<ReportId>,
    full: bool,
) -> Option<ResearchRow> {
    // Never loop through holds automatically. They are revisited once
    // untouched reports in both stages have been considered.
    let reviewed = book
        .review
        .history
        .iter()
        .map(|e| (e.first, e.report))
        .collect::<BTreeSet<_>>();
    let flags = rows
        .iter()
        .map(|r| {
            if full {
                passed(r) && !reviewed.contains(&(r.latest.revision, r.latest.report))
            } else {
                matches!(r.latest.action, ResearchAction::Joined)
            }
        })
        .collect::<Vec<_>>();
    let here = rows.iter().position(|r| Some(r.latest.report) == current);
    review_list::next_open(&flags, here).map(|i| rows[i].clone())
}

impl Desk {
    pub(super) fn review(&mut self, row: ResearchRow, w: &mut Window, cx: &mut Context<Self>) {
        self.open_screen(row, w, cx);
    }
    pub(super) fn open_screen(&mut self, row: ResearchRow, w: &mut Window, cx: &mut Context<Self>) {
        let full = passed(&row);
        self.show_screen(row, full, false, w, cx);
    }

    pub(super) fn start_screen(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(book) = self.data.book.as_ref() else {
            return;
        };
        for full in [false, true] {
            if let Some(row) = next(&self.rows, book, None, full) {
                return self.show_screen(row, full, true, w, cx);
            }
        }
        let flow = book.review.flow(&book.rows);
        let held = flow
            .first_pending
            .into_iter()
            .chain(flow.full_pending)
            .collect::<BTreeSet<_>>();
        if let Some(row) = self
            .rows
            .iter()
            .find(|r| held.contains(&r.latest.report))
            .or_else(|| self.rows.first())
            .cloned()
        {
            self.show_screen(row.clone(), passed(&row), false, w, cx);
        } else {
            self.fail(t("s-empty"), cx);
        }
    }

    fn show_screen(
        &mut self,
        row: ResearchRow,
        full: bool,
        queue: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let event = row.latest.clone();
        let work = row.work;
        let current = self
            .data
            .book
            .as_ref()
            .and_then(|b| b.review.current(&event))
            .cloned();
        let panel = Panel {
            row,
            current,
            full,
            queue,
            summary: t("busy").into(),
        };
        let values = panel
            .initial()
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        self.form(
            Mode::Review(Box::new(panel)),
            &values.iter().map(String::as_str).collect::<Vec<_>>(),
            w,
            cx,
        );
        let path = self.path.clone();
        let job = cx.background_spawn(async move {
            SqliteStore::read_selection(&path, &[work])
                .ok()?
                .pop()
                .filter(|p| ReportId::of(&p.citation_key) == Some(event.report))
                .map(|p| p.bibliography.abstract_text.unwrap_or_default())
        });
        cx.spawn(async move |desk, cx| {
            let summary = job.await;
            // The reviewer can leave or move on before the abstract arrives.
            let _ = desk.update(cx, |d, cx| {
                if let Mode::Review(panel) = &mut d.mode
                    && panel.row.latest == event
                {
                    panel.summary = summary.unwrap_or_else(|| t("stale").into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn submit_screen(&mut self, op: Operation, w: &mut Window, cx: &mut Context<Self>) {
        let Mode::Review(panel) = &self.mode else {
            return;
        };
        if !panel.queue {
            return self.run(op, cx);
        }
        if self.chosen_ids(cx).is_none() {
            return self.fail(t("library-changed"), cx);
        }
        let full = panel.full;
        let current = panel.row.latest.report;
        let project = self.project();
        let path = self.path.clone();
        self.busy = true;
        self.error.clear();
        let job = cx.background_spawn(async move { execute(&path, project, op) });
        cx.spawn_in(w, async move |desk, cx| {
            let data = job.await;
            // The window may have been closed during shutdown.
            let _ = desk.update_in(cx, |d, w, cx| {
                d.busy = false;
                let result = match data {
                    Ok(data) => data,
                    Err(e) => return d.fail(&e, cx),
                };
                if result.reload_failed {
                    d.cancel(cx);
                    return d.fail(t("refresh-error"), cx);
                }
                d.mode = Mode::Browse;
                d.inputs.clear();
                d.data = result;
                d.rebuild(cx);
                if d.project() == project
                    && let Some(b) = &d.data.book
                {
                    let row = next(&d.rows, b, Some(current), full);
                    if let Some(row) = row {
                        d.show_screen(row, full, true, w, cx);
                    }
                }
                d.data.message = t("saved").into();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn submit_full(&mut self, decision: FullDecision, w: &mut Window, cx: &mut Context<Self>) {
        let Mode::Review(panel) = &self.mode else {
            return;
        };
        let value = FullAssessment {
            decision,
            reason: self.value(0, cx),
            note: self.value(1, cx),
            study: self.value(2, cx),
        };
        if decision == FullDecision::Exclude && value.reason.is_empty() {
            return self.fail(t("required"), cx);
        }
        if decision != FullDecision::Include && !value.study.is_empty() {
            return self.fail(t("s-study-only"), cx);
        }
        if !value.valid() {
            return self.fail(t("invalid"), cx);
        }
        let op = Operation::Full(
            panel.row.latest.clone(),
            panel.current.as_ref().map(|e| e.revision),
            value,
        );
        self.submit_screen(op, w, cx);
    }

    pub(super) fn review_trail(&self, (events, full): &data::Trail, cx: &Context<Self>) -> Div {
        let mut body = v_flex()
            .gap_2()
            .child(heading(t("history")))
            .child(h_flex().child(back(cx)));
        for event in events.iter().rev() {
            body = body.child(
                v_flex()
                    .gap_1()
                    .p_2()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(muted(format!(
                        "#{}   {}   {}",
                        event.revision,
                        timestamp(event.recorded_at),
                        event.report.citation_id()
                    )))
                    .child(format!(
                        "{}   {}   {}",
                        t("s-first"),
                        verdict(&event.action),
                        note(event)
                    )),
            );
            {
                for e in full
                    .iter()
                    .filter(|e| e.report == event.report && e.first == event.revision)
                    .rev()
                {
                    let a = &e.value;
                    body = body.child(
                        v_flex()
                            .pl_5()
                            .gap_1()
                            .child(muted(format!(
                                "{} #{}   {}",
                                t("s-full"),
                                e.revision,
                                timestamp(e.recorded_at)
                            )))
                            .child(format!(
                                "{}   {}    {}",
                                full_label(a.decision),
                                a.reason,
                                a.note
                            ))
                            .when(!a.study.is_empty(), |v| {
                                v.child(format!("{}   {}", t("s-study"), a.study))
                            }),
                    );
                }
            }
        }
        body
    }
}

impl Panel {
    fn controls(&self, d: &Desk, cx: &Context<Desk>) -> Div {
        let mut line = h_flex().gap_2().flex_wrap();
        if self.full {
            for (id, decision) in [
                ("include", FullDecision::Include),
                ("hold", FullDecision::Hold),
                ("exclude", FullDecision::Exclude),
                ("s-unavailable", FullDecision::Unavailable),
            ] {
                line = line.child(
                    button(id, t(id), cx, move |d, w, cx| {
                        d.submit_full(decision, w, cx)
                    })
                    .when(decision == FullDecision::Include, |b| b.primary()),
                );
            }
        } else {
            for (key, choice) in [
                ("include", Decision::Include),
                ("hold", Decision::Hold),
                ("exclude", Decision::Exclude),
            ] {
                let latest = self.row.latest.clone();
                line = line.child(
                    button(key, t(key), cx, move |d, w, cx| {
                        if let Some(value) = Assessment::new(choice, &d.value(0, cx)) {
                            if latest.action == ResearchAction::Screened(value.clone()) {
                                d.cancel(cx);
                                return;
                            }
                            d.submit_screen(Operation::Screen(latest.clone(), value), w, cx)
                        } else {
                            d.fail(
                                t(if choice == Decision::Exclude {
                                    "required"
                                } else {
                                    "invalid"
                                }),
                                cx,
                            );
                        }
                    })
                    .when(choice == Decision::Include, |b| b.primary()),
                );
            }
        }
        line.child(back(cx))
            .when(self.changed(d, cx), |v| v.child(muted(t("s-draft"))))
    }

    fn navigation(&self, d: &Desk, cx: &Context<Desk>) -> Div {
        let locked = self.changed(d, cx);
        let mut nav = h_flex().gap_2().flex_wrap();
        if let Some(i) = d
            .rows
            .iter()
            .position(|r| r.latest.report == self.row.latest.report)
        {
            for (key, index) in [
                ("prev-paper", i.checked_sub(1)),
                ("next-paper", i.checked_add(1)),
            ] {
                let target = index.and_then(|j| d.rows.get(j)).cloned();
                let off = target.is_none();
                nav = nav.child(
                    button(key, t(key), cx, move |d, w, cx| {
                        if let Some(row) = &target {
                            d.open_screen(row.clone(), w, cx);
                        }
                    })
                    .disabled(locked || off),
                );
            }
            nav = nav.child(muted(format!("{} / {}", i + 1, d.rows.len())));
        }
        let work = self.row.work;
        let row = self.row.clone();
        let full = self.full;
        let queued = self.queue;
        nav.child(button("s-pdf", t("open-source"), cx, move |d, w, cx| {
            d.open_page(Place::paper(work, None), w, cx)
        }))
        .child(
            button("s-assess", t("a-title"), cx, move |d, w, cx| {
                d.open_appraisal(row.clone(), w, cx)
            })
            .disabled(locked),
        )
        .child(
            button("s-advance", t("s-advance"), cx, move |d, _, cx| {
                if let Mode::Review(p) = &mut d.mode {
                    p.queue = !queued;
                    cx.notify();
                }
            })
            .when(queued, |v| v.primary()),
        )
        .child(muted(t(if full { "s-full-help" } else { "s-first-help" })))
    }

    pub(super) fn render(&self, d: &Desk, cx: &Context<Desk>) -> Div {
        let row = &self.row;
        let id = row.latest.report;
        let locked = self.changed(d, cx);
        let mut stages = h_flex().gap_2().flex_wrap();
        for (full, key) in [(false, "s-first"), (true, "s-full")] {
            let item = row.clone();
            let status = if full {
                self.current
                    .as_ref()
                    .map_or(t("unreviewed"), |e| full_label(e.value.decision))
            } else {
                verdict(&row.latest.action)
            };
            let queue = self.queue;
            stages = stages.child(
                button(
                    key,
                    format!("{}   {status}", t(key)),
                    cx,
                    move |d, w, cx| d.show_screen(item.clone(), full, queue, w, cx),
                )
                .when(full == self.full, |b| b.primary())
                .disabled(locked || (full && !passed(row))),
            );
        }
        stages = stages.child(
            button("history", t("history"), cx, move |d, _, cx| {
                d.run(Operation::History(id), cx)
            })
            .disabled(locked),
        );
        let mut form = v_flex()
            .gap_3()
            .child(heading(row.title.clone()))
            .child(muted(id.citation_id()))
            .child(stages);
        if self.full {
            form = form
                .child(d.input(0, "s-reason"))
                .child(d.input(1, "s-note"))
                .child(d.input(2, "s-study"))
                .child(muted(t("s-group-hint")));
        } else {
            form = form
                .child(d.input(0, "reason"))
                .when(self.current.is_some(), |v| v.child(muted(t("s-reconfirm"))));
        }
        let removed = row.clone();
        form.child(self.controls(d, cx))
            .child(self.navigation(d, cx))
            .child(heading(t("brief")))
            .child(if self.summary.is_empty() {
                t("s-abstract-empty").to_owned()
            } else {
                self.summary.clone()
            })
            .child(muted(t("detach-note")))
            .child(
                h_flex().child(
                    button("detach", t("detach"), cx, move |d, w, cx| {
                        d.form(Mode::Remove(removed.clone()), &[], w, cx)
                    })
                    .disabled(locked),
                ),
            )
    }
}
