//! Table and Matrix address the same cells. Board cards are grouped by the
//! same typed key that drives the saved sort, independent of the visible page.
use super::workspace::verdict;
use super::*;

pub(super) const PAGE: usize = 32;

impl Book {
    pub(super) fn visible(&self, spec: &ViewSpec) -> Vec<ResearchRow> {
        let mut rows = self.rows.clone();
        spec.apply_with_labels(&mut rows, &self.fields, &self.cells, |col, row| {
            matches!(col, Column::Decision | Column::Field(_)).then(|| self.value(row, col))
        });
        rows
    }

    pub(super) fn field(&self, id: FieldId) -> Option<&Field> {
        self.fields.iter().find(|f| f.id == id)
    }

    pub(super) fn shown(&self, col: Column) -> bool {
        match col {
            Column::Field(id) => self.field(id).is_some_and(|f| !f.spec.hidden),
            _ => true,
        }
    }

    pub(super) fn label(&self, col: Column) -> String {
        match col {
            Column::Title => t("paper-title").into(),
            Column::Year => t("year").into(),
            Column::Decision => t("decision").into(),
            Column::Field(id) => self
                .field(id)
                .map(|f| {
                    let s = &f.spec;
                    if s.unit.is_empty() {
                        s.name.clone()
                    } else {
                        format!("{} ({})", s.name, s.unit)
                    }
                })
                .unwrap_or_default(),
        }
    }

    pub(super) fn value(&self, row: &ResearchRow, col: Column) -> String {
        match col {
            Column::Decision => verdict(&row.latest.action).into(),
            Column::Field(id) => match self.cells.get(&(row.latest.report, id)) {
                None | Some(Cell::Empty) => t("empty").into(),
                Some(Cell::NotApplicable) => t("na").into(),
                Some(Cell::Missing) => t("missing").into(),
                Some(Cell::Value(raw))
                    if self
                        .field(id)
                        .is_some_and(|f| f.spec.kind == FieldKind::Check) =>
                {
                    t(if raw == "true" { "yes" } else { "no" }).into()
                }
                Some(Cell::Value(raw)) => raw.clone(),
            },
            _ => col.display(row, &self.cells),
        }
    }

    pub(super) fn datum(
        &self,
        index: usize,
        row: &ResearchRow,
        col: Column,
        width: u16,
        cx: &Context<Desk>,
    ) -> impl IntoElement + use<> {
        let value = self.value(row, col);
        let interactive = col != Column::Year;
        let item = row.clone();
        let key = match col {
            Column::Field(id) => Some(id),
            _ => None,
        };
        div()
            .id(("datum", index))
            .flex_shrink_0()
            .w(px(f32::from(width)))
            .h(px(36.))
            .px_2()
            .py_2()
            .border_b_1()
            .border_r_1()
            .border_color(rgb(LINE))
            .truncate()
            .when(col == Column::Decision, |d| {
                d.text_color(rgb(ACCENT)).font_weight(FontWeight::SEMIBOLD)
            })
            .when(
                key.is_some_and(|id| !self.cells.contains_key(&(row.latest.report, id))),
                |d| d.text_color(rgb(MUTED)),
            )
            .child(value)
            .when(interactive, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(rgb(TINT)))
                    .on_click(cx.listener(move |desk, _, window, cx| {
                        if let Some(id) = key {
                            let Some(book) = desk.data.book.as_ref() else {
                                return;
                            };
                            let Some(field) = book.field(id) else {
                                return;
                            };
                            let value = book
                                .cells
                                .get(&(item.latest.report, id))
                                .cloned()
                                .unwrap_or_default();
                            let edit = Edit::new(&item, field, value);
                            desk.edit_cell(edit, window, cx);
                        } else {
                            desk.review(item.clone(), window, cx);
                        }
                    }))
            })
    }

    fn grid(&self, rows: &[ResearchRow], spec: &ViewSpec, cx: &Context<Desk>) -> Div {
        let columns: Vec<_> = spec
            .columns
            .iter()
            .copied()
            .filter(|&(c, _)| self.shown(c))
            .collect();
        let group = spec.group.filter(|&g| self.shown(g));
        // GPUI computes the horizontal scroll extent from its direct child.
        // Descendant cells can overflow a stretched flex container invisibly.
        let mut grid = v_flex().flex_shrink_0();
        match spec.kind {
            ViewKind::Matrix => {
                let w = columns
                    .iter()
                    .find(|(c, _)| *c == Column::Title)
                    .map_or(240, |&(_, w)| w);
                grid = grid.w(px(190. + f32::from(w) * rows.len() as f32));
                for (j, &(col, _)) in columns.iter().enumerate() {
                    let mut line = h_flex().flex_shrink_0().child(header(self.label(col), 190));
                    for (i, row) in rows.iter().enumerate() {
                        line = line.child(self.datum(i * columns.len() + j, row, col, w, cx));
                    }
                    grid = grid.child(line);
                }
            }
            ViewKind::Board => {
                let group = group.unwrap_or(Column::Decision);
                let mut lanes = h_flex().items_start().gap_3();
                let mut i = 0;
                let mut width = 0.;
                for chunk in rows.chunk_by(|a, b| self.same_group(a, b, group)) {
                    width += 272. + if i == 0 { 0. } else { 12. };
                    let name = self.value(&chunk[0], group);
                    let mut lane = v_flex()
                        .w(px(272.))
                        .flex_shrink_0()
                        .gap_2()
                        .p_2()
                        .rounded_md()
                        .bg(rgb(HOVER))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                            "{} ({})",
                            name,
                            chunk.len()
                        )));
                    for row in chunk {
                        let mut card = v_flex().bg(rgb(0xffffff)).rounded_md().overflow_hidden();
                        for (j, &(col, _)) in columns.iter().enumerate() {
                            if col == Column::Year && row.year.is_none() {
                                continue;
                            }
                            if let Column::Field(id) = col {
                                if !self.cells.contains_key(&(row.latest.report, id)) {
                                    continue;
                                }
                                card = card.child(muted(self.label(col)).px_2().pt_1());
                            }
                            card = card.child(self.datum(i * columns.len() + j, row, col, 256, cx));
                        }
                        lane = lane.child(card);
                        i += 1;
                    }
                    lanes = lanes.child(lane);
                }
                grid = grid.w(px(width)).child(lanes);
            }
            _ => {
                grid = grid.w(px(columns.iter().map(|(_, width)| f32::from(*width)).sum()));
                let mut line = h_flex().flex_shrink_0();
                for &(col, w) in &columns {
                    line = line.child(header(self.label(col), w));
                }
                grid = grid.child(line);
                for (i, row) in rows.iter().enumerate() {
                    if let Some(group) = group
                        && (i == 0 || !self.same_group(&rows[i - 1], row, group))
                    {
                        grid = grid.child(
                            muted(format!(
                                "{}   {}",
                                self.label(group),
                                self.value(row, group)
                            ))
                            .p_2(),
                        );
                    }
                    let mut line = h_flex().flex_shrink_0();
                    for (j, &(col, width)) in columns.iter().enumerate() {
                        line = line.child(self.datum(i * columns.len() + j, row, col, width, cx));
                    }
                    grid = grid.child(line);
                }
            }
        }
        grid
    }

    fn same_group(&self, a: &ResearchRow, b: &ResearchRow, col: Column) -> bool {
        col.same_group(a, b, &self.fields, &self.cells)
    }
}

fn header(label: String, width: u16) -> Div {
    div()
        .w(px(f32::from(width)))
        .h(px(36.))
        .px_2()
        .py_2()
        .flex_shrink_0()
        .truncate()
        .bg(rgb(TINT))
        .text_color(rgb(ACCENT))
        .border_r_1()
        .border_color(rgb(LINE))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
}

impl Desk {
    pub(super) fn active_view(&self) -> Option<&View> {
        let book = self.data.book.as_ref()?;
        book.views
            .iter()
            .find(|v| Some(v.id) == self.active)
            .or_else(|| book.views.first())
    }

    pub(super) fn rebuild(&mut self, cx: &mut Context<Self>) {
        let Some(book) = &self.data.book else {
            self.rows.clear();
            self.dash_summary = None;
            self.load_analysis(cx);
            return;
        };
        self.rows = if let Some(view) = self.active_view() {
            book.visible(&view.spec)
        } else {
            book.rows.clone()
        };
        self.dash_summary = self
            .active_view()
            .filter(|view| view.spec.kind == ViewKind::Dashboard)
            .map(|view| dashboard::Dashboard::distribution(book, &self.rows, &view.spec, None));
        self.page = self.page.min(self.rows.len().saturating_sub(1) / PAGE);
        self.scroll = gpui::ScrollHandle::new();
        self.load_analysis(cx);
    }

    pub(super) fn browse(&self, book: &Book, cx: &Context<Self>) -> Div {
        let current = self.active_view();
        let fallback = ViewSpec::new(t("table"), ViewKind::Table);
        let spec = current.map_or(&fallback, |v| &v.spec);
        let mut tabs = h_flex().gap_1().flex_wrap();
        for (i, v) in book.views.iter().enumerate() {
            let id = v.id;
            tabs = tabs.child(
                button(("view", i), v.spec.name.clone(), cx, move |d, _, cx| {
                    d.active = Some(id);
                    d.page = 0;
                    d.atlas.quick = None;
                    d.rebuild(cx);
                    cx.notify();
                })
                .when(current.is_some_and(|v| v.id == id), |b| b.primary()),
            );
        }
        if let Some(view) = current {
            let edit = view.clone();
            tabs = tabs.child(button("settings", t("layout"), cx, move |d, w, cx| {
                d.edit_layout(Some(edit.clone()), w, cx)
            }));
        }
        tabs = tabs.child(
            button("new-layout", t("new-layout"), cx, |d, w, cx| {
                d.edit_layout(None, w, cx)
            })
            .ghost(),
        );
        let total = self.rows.len();
        let page = self.page;
        let first = page * PAGE;
        let end = (first + PAGE).min(total);
        let panel = v_flex()
            .w_full()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(heading(book.project.spec.name().to_owned()))
                    .child(
                        button("add", t("add"), cx, |d, w, cx| d.prepare(false, w, cx)).primary(),
                    )
                    .child(button("fields", t("fields"), cx, |d, w, cx| {
                        d.form(Mode::Fields, &[], w, cx)
                    }))
                    .child(button("past", t("past"), cx, |d, _, cx| {
                        d.run(Operation::Past, cx)
                    }))
                    .child(
                        button("extract", t("extract"), cx, move |d, w, cx| {
                            d.jump_work(first, w, cx)
                        })
                        .disabled(total == 0),
                    )
                    .child(super::workspace::tools(cx)),
            )
            .when(!book.project.spec.objective().is_empty(), |v| {
                v.child(muted(book.project.spec.objective().to_owned()))
            })
            .child(tabs);
        let kind = self.presentation();
        let analytical = explore::VIEWS.iter().any(|(k, _)| *k == kind);
        let panel = if analytical {
            panel.child(self.analysis_tabs(cx))
        } else {
            panel
        };
        if analytical && kind != ViewKind::Gallery {
            return panel.child(self.analysis_view(cx));
        }
        if !analytical && let Some(dash) = &self.dash_summary {
            return panel.child(self.dashboard(dash, cx));
        }
        let mut tools = h_flex().gap_2().flex_wrap().child(muted(format!(
            "{} / {} {}",
            total,
            book.rows.len(),
            t("works")
        )));
        if !spec.filter.is_empty() {
            tools = tools.child(muted(format!("{}   {}", t("filtered"), spec.filter)));
        }
        if total > PAGE {
            tools = tools
                .child(
                    button("prev", "<", cx, move |d, _, cx| {
                        d.scroll = gpui::ScrollHandle::new();
                        d.page = page.saturating_sub(1);
                        d.load_gallery(cx);
                        cx.notify();
                    })
                    .disabled(page == 0),
                )
                .child(format!("{} / {}", page + 1, total.div_ceil(PAGE)))
                .child(
                    button("next", ">", cx, move |d, _, cx| {
                        d.scroll = gpui::ScrollHandle::new();
                        d.page = page + 1;
                        d.load_gallery(cx);
                        cx.notify();
                    })
                    .disabled(end == total),
                );
        }
        if kind == ViewKind::Gallery && total > 0 {
            return panel.child(tools).child(self.gallery_cards(
                book,
                &self.rows[first..end],
                spec,
                cx,
            ));
        }
        for (key, delta) in [("left", 260.), ("right", -260.)] {
            tools = tools.child(
                button(key, t(key), cx, move |d, _, cx| {
                    let mut offset = d.scroll.offset();
                    offset.x = (offset.x + px(delta))
                        .min(px(0.))
                        .max(-d.scroll.max_offset().x);
                    d.scroll.set_offset(offset);
                    cx.notify();
                })
                .ghost(),
            );
        }
        if total > PAGE {
            tools = tools.child(muted(format!(
                "{} {}-{} / {}",
                t("page-range"),
                first + 1,
                end,
                total
            )));
        }
        panel
            .child(tools)
            .child(muted(t(if book.rows.is_empty() {
                "pick"
            } else if total == 0 {
                "no-matches"
            } else {
                "review-hint"
            })))
            .child(
                div()
                    .id("worksheet-scroll")
                    .w_full()
                    .overflow_x_scroll()
                    .track_scroll(&self.scroll)
                    .child(book.grid(&self.rows[first..end], spec, cx)),
            )
    }
}
