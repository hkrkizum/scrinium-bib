//! A source log is explicit. Repeating a lookup for reading must not inflate PRISMA.
use super::review_list::Records;
use super::*;
use reference_domain::review::SearchSpec;
use time::OffsetDateTime;

const PAGE: usize = 32;
const LABELS: [&str; 8] = [
    "log-source",
    "log-date",
    "log-query",
    "log-target",
    "log-method",
    "log-model",
    "log-version",
    "log-reason",
];

fn details(s: &SearchSpec) -> [&str; 8] {
    [
        &s.source,
        &s.date,
        &s.query,
        &s.target,
        &s.method,
        &s.model,
        &s.index_version,
        &s.duplicate_reason,
    ]
}

pub(super) struct Draft {
    records: Records<ReportId>,
    previous: BTreeSet<ReportId>,
    page: usize,
    captured: Option<SearchSpec>,
}

impl Desk {
    pub(super) fn open_batches(&mut self, cx: &mut Context<Self>) {
        self.mode = Mode::Batches(None, 0);
        self.inputs.clear();
        self.error.clear();
        self.data.message.clear();
        cx.notify();
    }

    pub(super) fn start_log(
        &mut self,
        from_search: Option<(SearchSpec, BTreeSet<ReferenceId>)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(b) = &self.data.book else { return };
        let previous = b
            .review
            .batches
            .iter()
            .flat_map(|batch| batch.records.iter().map(|r| r.report))
            .collect();
        let captured = from_search.is_some();
        let (mut spec, records) = if let Some((spec, works)) = from_search {
            let records = Records::from_reports(
                b.rows
                    .iter()
                    .filter(|row| works.contains(&row.work))
                    .map(|r| r.latest.report),
            );
            if records.total() != works.len() {
                return self.fail(t("log-outsiders"), cx);
            }
            (spec, records)
        } else {
            (
                SearchSpec {
                    date: OffsetDateTime::now_utc().date().to_string(),
                    ..Default::default()
                },
                Records::default(),
            )
        };
        spec.duplicate_reason = t("log-same").into();
        let draft = Draft {
            records,
            previous,
            page: 0,
            captured: captured.then(|| spec.clone()),
        };
        let fields = details(&spec);
        self.form(
            Mode::Batch(Box::new(draft)),
            if captured { &fields[7..] } else { &fields },
            w,
            cx,
        );
    }
    fn record_batch(&mut self, cx: &mut Context<Self>) {
        let Mode::Batch(draft) = &self.mode else {
            return;
        };
        let spec = if let Some(captured) = &draft.captured {
            SearchSpec {
                duplicate_reason: self.value(0, cx),
                ..captured.clone()
            }
        } else {
            SearchSpec {
                source: self.value(0, cx),
                date: self.value(1, cx),
                query: self.value(2, cx),
                target: self.value(3, cx),
                method: self.value(4, cx),
                model: self.value(5, cx),
                index_version: self.value(6, cx),
                duplicate_reason: self.value(7, cx),
            }
        };
        let duplicates = draft.duplicates();
        if !spec.valid(duplicates != 0) || (draft.records.total() == 0 && spec.query.is_empty()) {
            return self.fail(t("log-invalid"), cx);
        }
        self.run(Operation::Log(Box::new(spec), draft.records.expand()), cx);
    }

    pub(super) fn batches(&self, index: Option<usize>, page: usize, cx: &Context<Self>) -> Div {
        let mut body = v_flex().gap_2().child(heading(t("log-title")));
        let Some(b) = &self.data.book else {
            return body;
        };
        let history = &b.review.batches;
        if let Some(batch) = index.and_then(|i| history.get(i)) {
            body = body
                .child(
                    h_flex().child(button("log-back", t("cancel"), cx, |d, _, cx| {
                        d.open_batches(cx)
                    })),
                )
                .child(muted(format!(
                    "#{}    {}    {} {}",
                    batch.id,
                    screening::timestamp(batch.recorded_at),
                    t("log-records"),
                    batch.records.len()
                )));
            for (key, value) in LABELS.into_iter().zip(details(&batch.spec)) {
                if !value.is_empty() {
                    body = body.child(div().child(format!("{}    {value}", t(key))));
                }
            }
            body = body.child(pager(page, batch.records.len(), cx));
            let rows = b
                .rows
                .iter()
                .map(|r| (r.latest.report, r))
                .collect::<std::collections::BTreeMap<_, _>>();
            for (i, entry) in batch
                .records
                .iter()
                .enumerate()
                .skip(page * PAGE)
                .take(PAGE)
            {
                let id = entry.report;
                let row = rows.get(&id).copied().cloned();
                let title = row
                    .as_ref()
                    .map_or_else(|| id.citation_id(), |r| r.title.clone());
                let flag = if entry.duplicate {
                    t("log-repeat")
                } else {
                    t("log-original")
                };
                body = body.child(
                    div()
                        .id(("log-item", i))
                        .py_1()
                        .border_b_1()
                        .border_color(rgb(LINE))
                        .cursor_pointer()
                        .hover(|v| v.bg(rgb(HOVER)))
                        .child(format!("{}    {flag}    {title}", i + 1))
                        .on_click(cx.listener(move |d, _, w, cx| {
                            if let Some(row) = &row {
                                d.open_screen(row.clone(), w, cx);
                            } else {
                                d.run(Operation::History(id), cx);
                            }
                        })),
                );
            }
            return body;
        }
        body = body
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        button("new-log", t("log-add"), cx, |d, w, cx| {
                            d.start_log(None, w, cx)
                        })
                        .primary(),
                    )
                    .child(back(cx)),
            )
            .child(muted(t("log-guide")))
            .child(pager(page, history.len(), cx))
            .when(history.is_empty(), |v| v.child(t("none")));
        for (i, batch) in history
            .iter()
            .enumerate()
            .rev()
            .skip(page * PAGE)
            .take(PAGE)
        {
            let n = batch.records.len();
            let dup = batch.records.iter().filter(|r| r.duplicate).count();
            body = body.child(
                v_flex()
                    .id(("log-detail", i))
                    .gap_1()
                    .p_2()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .cursor_pointer()
                    .hover(|v| v.bg(rgb(HOVER)))
                    .child(format!(
                        "#{}    {}    {}    {} {n}    {} {dup}",
                        batch.id,
                        batch.spec.date,
                        batch.spec.source,
                        t("log-records"),
                        t("log-dups")
                    ))
                    .child(muted(batch.spec.query.clone()))
                    .on_click(cx.listener(move |d, _, _, cx| {
                        d.mode = Mode::Batches(Some(i), 0);
                        cx.notify();
                    })),
            );
        }
        body
    }
}

fn pager(page: usize, total: usize, cx: &Context<Desk>) -> Div {
    let mut nav = h_flex().gap_2();
    if total > PAGE {
        let pages = total.div_ceil(PAGE);
        for (key, i) in [
            ("prev", page.saturating_sub(1)),
            ("next", (page + 1).min(pages - 1)),
        ] {
            nav = nav.child(
                button(key, t(key), cx, move |d, _, cx| {
                    match &mut d.mode {
                        Mode::Batch(form) => form.page = i,
                        Mode::Batches(_, p) => *p = i,
                        _ => return,
                    }
                    cx.notify();
                })
                .disabled(page == i),
            );
        }
        nav = nav.child(muted(format!("{} / {pages}", page + 1)));
    }
    nav
}

impl Draft {
    fn duplicates(&self) -> usize {
        self.records.duplicates(self.previous.iter().copied())
    }
    fn select(
        &mut self,
        scope: &str,
        rows: &[ResearchRow],
        visible: &[ResearchRow],
        chosen: &[(ReportId, String)],
    ) {
        let selected = chosen.iter().map(|p| p.0).collect::<BTreeSet<_>>();
        let ids = if scope == "scope-view" { visible } else { rows };
        self.records =
            Records::from_reports(
                ids.iter()
                    .map(|r| r.latest.report)
                    .filter(|id| match scope {
                        "log-selected" => selected.contains(id),
                        "scope-view" | "scope-project" => true,
                        "log-untracked" => !self.previous.contains(id),
                        _ => false,
                    }),
            );
        self.page = 0;
    }

    pub(super) fn render(&self, d: &Desk, cx: &Context<Desk>) -> Div {
        let n = self.records.total();
        let mut panel = v_flex().gap_2().child(heading(t("log-add"))).child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    button("submit-batch", t("save"), cx, |d, _, cx| d.record_batch(cx)).primary(),
                )
                .child(back(cx))
                .child(muted(format!(
                    "{} {n}     {} {}",
                    t("log-records"),
                    t("log-dups"),
                    self.duplicates()
                ))),
        );
        if let Some(spec) = &self.captured {
            panel = panel.child(muted(t("log-captured")));
            for (i, key) in LABELS[..7].iter().enumerate() {
                panel = panel.child(div().child(format!("{}    {}", t(key), details(spec)[i])));
            }
            panel = panel.child(d.input(0, LABELS[7]));
        } else {
            for pair in [[0, 1], [2, 3], [4, 5], [6, 7]] {
                panel =
                    panel.child(h_flex().gap_2().w_full().children(
                        pair.map(|i| div().min_w_0().flex_1().child(d.input(i, LABELS[i]))),
                    ));
            }
        }
        let Some(book) = &d.data.book else {
            return panel;
        };
        if self.captured.is_none() {
            panel = panel.child(muted(t("log-pick"))).child(
                h_flex().gap_2().flex_wrap().children(
                    [
                        "scope-project",
                        "scope-view",
                        "log-selected",
                        "log-untracked",
                        "log-clear",
                    ]
                    .map(|key| {
                        button(key, t(key), cx, move |d, _, cx| {
                            if let Mode::Batch(draft) = &mut d.mode
                                && let Some(book) = &d.data.book
                            {
                                draft.select(key, &book.rows, &d.rows, &d.choices);
                                cx.notify();
                            }
                        })
                    }),
                ),
            );
        }
        if n == 0 {
            panel = panel.child(muted(t("log-zero")));
        }
        let rows = book
            .rows
            .iter()
            .filter(|row| self.captured.is_none() || self.records.count(row.latest.report) > 0)
            .collect::<Vec<_>>();
        panel = panel.child(pager(self.page, rows.len(), cx));
        for (i, row) in rows
            .into_iter()
            .enumerate()
            .skip(self.page * PAGE)
            .take(PAGE)
        {
            let id = row.latest.report;
            let count = self.records.count(id);
            let mut entry = h_flex()
                .gap_2()
                .child(div().w(px(45.)).child(count.to_string()));
            if self.captured.is_none() {
                for (name, sign) in [("-", -1), ("+", 1)] {
                    entry = entry.child(
                        button((name, i), name, cx, move |d, _, cx| {
                            if let Mode::Batch(draft) = &mut d.mode {
                                draft.records.adjust(id, sign);
                                cx.notify();
                            }
                        })
                        .disabled(sign < 0 && count == 0),
                    );
                }
            }
            panel = panel.child(
                entry
                    .when(self.previous.contains(&id) || count > 1, |v| {
                        v.child(muted(t("log-repeat")))
                    })
                    .child(div().truncate().flex_1().child(row.title.clone())),
            );
        }
        panel
    }
}
