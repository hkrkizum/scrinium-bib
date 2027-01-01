use super::*;
use reference_domain::relations::Candidates;

const PAGE: usize = 24;

fn proof(d: &Duplicate) -> String {
    let mut items = Vec::new();
    for (yes, reason) in [
        (d.conflict, t("atlas-conflict")),
        (d.doi, "DOI"),
        (d.pmid, "PMID"),
        (d.title, t("paper-title")),
        (d.author, t("atlas-author")),
        (d.year, t("year")),
    ] {
        if yes {
            items.push(reason.to_owned());
        }
    }
    if let Some(score) = d.cosine {
        items.push(format!("cos {score:.3}"));
    }
    items.join("   ")
}

fn group_number(group: Option<usize>) -> String {
    group
        .map(|n| (n + 1).to_string())
        .unwrap_or_else(|| "-".into())
}

impl Desk {
    pub(super) fn copy_analysis(&mut self, cx: &mut Context<Self>) {
        let Some(Ok(result)) = &self.atlas.result else {
            return;
        };
        let title = |id| safe(&self.rows[self.atlas.positions[&id]].title);
        let report = |id| {
            self.rows[self.atlas.positions[&id]]
                .latest
                .report
                .citation_id()
        };
        let mut lines = Vec::new();
        match result {
            Output::Graph(g) => {
                lines.push("Relation\tFrom\tTo\tSource".into());
                if self.atlas.bylines {
                    for pair in &g.pairs {
                        lines.push(format!(
                            "Coauthor\t{}\t{}\t{}",
                            safe(&pair.first),
                            safe(&pair.second),
                            title(pair.work)
                        ));
                    }
                } else {
                    for e in &g.edges {
                        if self.atlas.relation.is_none_or(|r| r == e.kind) {
                            lines.push(format!(
                                "{:?}\t{}\t{}\t{}",
                                e.kind,
                                title(e.from),
                                title(e.to),
                                safe(&e.source)
                            ));
                        }
                    }
                }
            }
            Output::Pairs { candidates, .. } => {
                lines.push("Left\tRight\tEvidence\tLeft ID\tRight ID".into());
                for pair in &candidates.rows {
                    lines.push(format!(
                        "{}\t{}\t{}\t{}\t{}",
                        title(pair.left),
                        title(pair.right),
                        safe(&proof(pair)),
                        report(pair.left),
                        report(pair.right)
                    ));
                }
            }
            Output::Plot { points, .. } if self.presentation() == ViewKind::Priority => {
                lines.push("Title\tPriority".into());
                for i in priority(points) {
                    if let Some(score) = points[i].priority {
                        lines.push(format!("{}\t{score:.6}", safe(&self.rows[i].title)));
                    }
                }
            }
            Output::Plot { points, .. } => {
                lines.push("Title\tPC1\tPC2\tGroup\tRegion".into());
                for (row, p) in self.rows.iter().zip(points.iter()) {
                    lines.push(format!(
                        "{}\t{:.5}\t{:.5}\t{}\t{}",
                        safe(&row.title),
                        p.x,
                        p.y,
                        group_number(p.group),
                        group_number(p.density)
                    ));
                }
            }
        }
        self.data.message = format!("{}  {}", t("atlas-copied"), lines.len() - 1);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(lines.join("\n")));
        cx.notify();
    }

    pub(super) fn paper_line(&self, index: usize, badge: String, cx: &Context<Self>) -> Div {
        let row = &self.rows[index];
        h_flex()
            .gap_2()
            .w_full()
            .child(muted(badge))
            .child(
                div()
                    .id(("study", index))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(ACCENT))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(TINT)))
                    .child(row.title.clone())
                    .on_click(cx.listener(move |d, _, w, cx| {
                        if let Some(r) = d.rows.get(index) {
                            d.review(r.clone(), w, cx);
                        }
                    })),
            )
            .child(muted(workspace::verdict(&row.latest.action)))
            .child(button(("read-pdf", index), "PDF", cx, move |d, w, cx| {
                d.jump_work(index, w, cx)
            }))
    }

    pub(super) fn list_page(
        &self,
        n: usize,
        size: usize,
        cx: &Context<Self>,
    ) -> (Div, std::ops::Range<usize>) {
        let page = self.atlas.page.min(n.saturating_sub(1) / size);
        let a = page * size;
        let b = (a + size).min(n);
        let mut bar = h_flex().gap_2();
        if n == 0 {
            return (bar.child(muted(t("atlas-none"))), 0..0);
        }
        if n > size {
            for (key, text, enabled, next) in [
                ("prior-slice", "<", a > 0, page.saturating_sub(1)),
                ("next-slice", ">", b < n, page + 1),
            ] {
                bar = bar.child(
                    button(key, text, cx, move |d, _, cx| {
                        d.atlas.page = next;
                        d.atlas.focus = None;
                        cx.notify();
                    })
                    .disabled(!enabled),
                );
            }
        }
        (bar.child(muted(format!("{}-{} / {n}", a + 1, b))), a..b)
    }

    pub(super) fn graph(&self, graph: &Network, cx: &Context<Self>) -> Div {
        let p = &self.atlas;
        let mut opts = h_flex().gap_1().flex_wrap();
        for (key, filter) in [
            ("atlas-all", None),
            ("atlas-cites", Some(Relation::Citation)),
            ("atlas-shared", Some(Relation::SharedAuthor)),
            ("atlas-links", Some(Relation::ProjectLink)),
            ("atlas-bylines", None),
        ] {
            let byline = key == "atlas-bylines";
            opts = opts.child(
                button(key, t(key), cx, move |d, _, cx| {
                    d.atlas.relation = filter;
                    d.atlas.bylines = byline;
                    d.atlas.page = 0;
                    cx.notify();
                })
                .when(p.bylines == byline && p.relation == filter, |b| b.primary()),
            );
        }
        let mut panel = v_flex().gap_2().child(opts).child(muted(t("atlas-origin")));
        if graph.truncated {
            panel = panel.child(muted(t("atlas-truncated")));
        }
        if graph.unresolved > 0 {
            panel = panel.child(muted(format!(
                "{}  {}",
                t("atlas-unresolved"),
                graph.unresolved
            )));
        }
        if p.bylines {
            let (nav, range) = self.list_page(graph.pairs.len(), PAGE, cx);
            panel = panel.child(nav);
            for i in range {
                let pair = &graph.pairs[i];
                let pos = p.positions[&pair.work];
                panel = panel.child(
                    h_flex()
                        .gap_2()
                        .child(muted(format!("{}  +  {}", pair.first, pair.second)))
                        .child(self.edge_link(pos, ("byline", i), cx)),
                );
            }
            return panel;
        }
        let edges = graph
            .edges
            .iter()
            .filter(|e| p.relation.is_none_or(|r| r == e.kind))
            .collect::<Vec<_>>();
        let (nav, range) = self.list_page(edges.len(), 8, cx);
        panel = panel.child(nav);
        if !edges.is_empty() {
            panel = panel.child(self.graph_plot(&edges[range.clone()], cx));
        }
        for (n, e) in edges[range].iter().enumerate() {
            let (key, arrow) = match e.kind {
                Relation::Citation => ("atlas-cites", " -> "),
                Relation::SharedAuthor => ("atlas-shared", " + "),
                Relation::ProjectLink => ("atlas-links", " -> "),
            };
            let a = p.positions[&e.from];
            let b = p.positions[&e.to];
            panel = panel.child(
                v_flex()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .pb_1()
                    .child(
                        h_flex()
                            .gap_1()
                            .child(self.edge_link(a, ("from", n), cx))
                            .child(arrow)
                            .child(self.edge_link(b, ("to", n), cx)),
                    )
                    .child(muted(format!("{}   {}", t(key), e.source))),
            );
        }
        panel
    }

    fn edge_link(
        &self,
        i: usize,
        id: (&'static str, usize),
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .id(id)
            .flex_1()
            .min_w_0()
            .truncate()
            .cursor_pointer()
            .text_color(rgb(ACCENT))
            .child(format!("{}  {}", i + 1, self.rows[i].title))
            .hover(|s| s.bg(rgb(TINT)))
            .on_click(cx.listener(move |d, _, w, cx| {
                if let Some(row) = d.rows.get(i) {
                    d.review(row.clone(), w, cx);
                }
            }))
    }

    pub(super) fn pairs(
        &self,
        candidates: &Candidates,
        ids: &HashMap<ReferenceId, String>,
        cx: &Context<Self>,
    ) -> Div {
        let (nav, range) = self.list_page(candidates.rows.len(), PAGE, cx);
        let mut panel = v_flex().gap_2().child(muted(t("atlas-check"))).child(nav);
        if candidates.truncated {
            panel = panel.child(muted(t("atlas-truncated")));
        }
        for n in range {
            let pair = &candidates.rows[n];
            let mut card = v_flex()
                .gap_1()
                .py_2()
                .border_b_1()
                .border_color(rgb(LINE))
                .child(
                    div()
                        .text_color(rgb(if pair.conflict { ERROR } else { INK }))
                        .child(proof(pair)),
                );
            for (key, id) in [("first", pair.left), ("second", pair.right)] {
                let pos = self.atlas.positions[&id];
                card = card
                    .child(
                        h_flex()
                            .child(self.edge_link(pos, (key, n), cx))
                            .child(muted(
                                self.rows[pos]
                                    .year
                                    .map(|v| v.to_string())
                                    .unwrap_or_default(),
                            )),
                    )
                    .child(muted(ids[&id].clone()));
            }
            panel = panel.child(card);
        }
        panel
    }

    pub(super) fn queue(&self, points: &[Point], cx: &Context<Self>) -> Div {
        let mut panel = v_flex().gap_2().child(muted(t("atlas-queue")));
        let count = |l| self.rows.iter().filter(|r| label(r) == l).count();
        let yes = count(Label::Include);
        let no = count(Label::Exclude);
        panel = panel.child(muted(format!(
            "{} {yes}    {} {no}    {} {}",
            t("include"),
            t("exclude"),
            t("hold"),
            count(Label::Hold)
        )));
        let order = priority(points);
        if yes == 0 || no == 0 {
            return panel.child(muted(t("atlas-need-labels")));
        }
        let (nav, slice) = self.list_page(order.len(), PAGE, cx);
        panel = panel.child(nav);
        for n in slice {
            let i = order[n];
            panel = panel.child(self.paper_line(
                i,
                format!("{}   {:.3}", n + 1, points[i].priority.unwrap_or_default()),
                cx,
            ));
        }
        panel
    }
}
