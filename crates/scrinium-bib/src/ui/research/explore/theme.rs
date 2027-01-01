//! Only an explicit, reviewed assignment can turn a suggestion into a value.
use super::*;
use std::collections::BTreeMap;

fn region(point: &Point, density: bool) -> Option<usize> {
    if density { point.density } else { point.group }
}

fn caption(g: Option<usize>) -> String {
    g.map(|i| format!("#{}", i + 1))
        .unwrap_or_else(|| t("atlas-noise").into())
}

impl Desk {
    pub(super) fn themes(&self, points: &[Point], cx: &Context<Self>) -> Div {
        let p = &self.atlas;
        let mut options = h_flex().gap_1().flex_wrap();
        for (dense, key) in [(false, "atlas-kmeans"), (true, "atlas-density")] {
            options = options.child(
                button(key, t(key), cx, move |d, _, cx| {
                    d.atlas.density = dense;
                    d.atlas.group = None;
                    d.atlas.page = 0;
                    cx.notify();
                })
                .when(dense == p.density, |b| b.primary()),
            );
        }
        if !p.density {
            options = options.child(muted(format!("k = {}", p.groups)));
            for (id, sign, k) in [("less", "−", p.groups - 1), ("more", "+", p.groups + 1)] {
                options = options.child(
                    button(id, sign, cx, move |d, _, cx| {
                        d.atlas.groups = k;
                        d.load_analysis(cx);
                        cx.notify();
                    })
                    .disabled(!(1..=32).contains(&k)),
                );
            }
        }
        let mut counts = BTreeMap::<_, usize>::new();
        let mut visible = Vec::new();
        for (i, point) in points.iter().enumerate() {
            let g = region(point, p.density);
            *counts.entry(g).or_default() += 1;
            if p.group.is_none_or(|v| v == g) {
                visible.push(i);
            }
        }
        let mut filters = h_flex().gap_1().flex_wrap().child(
            button("atlas-all", t("atlas-all"), cx, |d, _, cx| {
                d.atlas.group = None;
                d.atlas.page = 0;
                cx.notify();
            })
            .when(p.group.is_none(), |b| b.primary()),
        );
        for (i, (g, n)) in counts.into_iter().enumerate() {
            filters = filters.child(
                button(
                    ("group", i),
                    format!("{}  ({n})", caption(g)),
                    cx,
                    move |d, _, cx| {
                        d.atlas.group = Some(g);
                        d.atlas.page = 0;
                        cx.notify();
                    },
                )
                .when(p.group == Some(g), |b| b.primary()),
            );
        }
        let (nav, slice) = self.list_page(visible.len(), 24, cx);
        let mut body = v_flex()
            .gap_2()
            .child(options)
            .child(muted(t(if p.density {
                "atlas-density-help"
            } else {
                "atlas-group-help"
            })))
            .child(filters);
        if let Some(Some(group)) = p.group {
            let members: Vec<_> = visible.iter().map(|&i| self.rows[i].clone()).collect();
            body = body.child(
                h_flex().child(
                    button("atlas-assign", t("atlas-assign"), cx, move |d, w, cx| {
                        let target = d.data.book.as_ref().and_then(|b| {
                            b.fields
                                .iter()
                                .find(|f| {
                                    !f.spec.hidden
                                        && f.spec.kind == FieldKind::Text
                                        && f.spec.name == t("theme")
                                })
                                .cloned()
                        });
                        let draft = Assignment {
                            group,
                            target,
                            members: members.clone(),
                            skip: BTreeSet::new(),
                            page: 0,
                        };
                        d.form(Mode::Assign(Box::new(draft)), &["", t("theme")], w, cx);
                    })
                    .primary(),
                ),
            );
        }
        body = body.child(nav);
        for &i in &visible[slice] {
            body = body.child(self.paper_line(i, caption(region(&points[i], p.density)), cx));
        }
        body
    }

    fn commit_group(&mut self, cx: &mut Context<Self>) {
        let (Mode::Assign(a), Some(book)) = (&self.mode, &self.data.book) else {
            return;
        };
        let label = self.value(0, cx);
        let name = self.value(1, cx);
        let selected = a
            .members
            .iter()
            .filter(|r| a.available(book, r) && !a.skip.contains(&r.latest.report))
            .map(|r| r.latest.clone())
            .collect::<Vec<_>>();
        if selected.is_empty() || label.is_empty() || (a.target.is_none() && name.is_empty()) {
            return self.fail(t("invalid"), cx);
        }
        let Some((ScopeStamp::Visible(source), model)) = self
            .atlas
            .source
            .as_ref()
            .map(|(scope, model)| (scope.as_ref(), model))
        else {
            return self.fail(t("stale"), cx);
        };
        self.run(
            Operation::Theme(Box::new(Proposal {
                field: a.target.clone(),
                name,
                members: selected,
                label,
                source: source.clone(),
                model: model.clone(),
            })),
            cx,
        );
    }
}

pub(crate) struct Assignment {
    group: usize,
    target: Option<Field>,
    members: Vec<ResearchRow>,
    skip: BTreeSet<ReportId>,
    page: usize,
}

impl Assignment {
    fn available(&self, book: &Book, row: &ResearchRow) -> bool {
        self.target
            .as_ref()
            .is_none_or(|f| eligible(book.cells.get(&(row.latest.report, f.id))))
    }

    pub(in crate::ui::research) fn render(&self, d: &Desk, cx: &Context<Desk>) -> Div {
        let Some(book) = &d.data.book else {
            return div();
        };
        let mut bar = h_flex().gap_1().flex_wrap();
        let destinations = book
            .fields
            .iter()
            .filter(|f| !f.spec.hidden && f.spec.kind == FieldKind::Text);
        for (index, field) in std::iter::once(None)
            .chain(destinations.map(Some))
            .enumerate()
        {
            let name = field.map_or_else(|| t("atlas-new").to_owned(), |f| f.spec.name.clone());
            let chosen = self.target.as_ref() == field;
            let target = field.cloned();
            bar = bar.child(
                button(("target", index), name, cx, move |d, _, cx| {
                    if let Mode::Assign(a) = &mut d.mode {
                        a.target = target.clone();
                        cx.notify();
                    }
                })
                .when(chosen, |b| b.primary()),
            );
        }
        let mut body = v_flex()
            .gap_2()
            .child(heading(format!(
                "{}  #{}",
                t("atlas-assign"),
                self.group + 1
            )))
            .child(muted(t("atlas-protected")))
            .child(d.input(0, "atlas-name"))
            .child(bar);
        if self.target.is_none() {
            body = body.child(d.input(1, "atlas-column"));
        }
        let n = self
            .members
            .iter()
            .filter(|r| self.available(book, r) && !self.skip.contains(&r.latest.report))
            .count();
        let mut tools = h_flex()
            .gap_1()
            .child(
                button("confirm", format!("{} ({n})", t("save")), cx, |d, _, cx| {
                    d.commit_group(cx)
                })
                .primary()
                .disabled(n == 0),
            )
            .child(back(cx));
        let total = self.members.len();
        let start = self.page * 24;
        let end = (start + 24).min(total);
        if total > 24 {
            tools = tools.child(muted(format!("{}-{end} / {total}", start + 1)));
            for (id, title, page) in [
                ("left", "<", self.page.saturating_sub(1)),
                ("right", ">", self.page + 1),
            ] {
                tools = tools.child(
                    button(id, title, cx, move |d, _, cx| {
                        if let Mode::Assign(a) = &mut d.mode {
                            a.page = page;
                            cx.notify();
                        }
                    })
                    .disabled(page == self.page || page * 24 >= total),
                );
            }
        }
        body = body.child(tools);
        for (index, row) in self.members[start..end].iter().enumerate() {
            let i = row.latest.report;
            let can = self.available(book, row);
            let state = if !can {
                "atlas-existing"
            } else if self.skip.contains(&i) {
                "atlas-skip"
            } else {
                "atlas-apply"
            };
            body = body.child(
                h_flex()
                    .gap_2()
                    .child(
                        button(("member", start + index), t(state), cx, move |d, _, cx| {
                            if let Mode::Assign(a) = &mut d.mode {
                                if !a.skip.insert(i) {
                                    a.skip.remove(&i);
                                }
                                cx.notify();
                            }
                        })
                        .disabled(!can)
                        .when(can && !self.skip.contains(&i), |b| b.primary()),
                    )
                    .child(div().flex_1().child(row.title.clone())),
            );
        }
        body
    }
}
