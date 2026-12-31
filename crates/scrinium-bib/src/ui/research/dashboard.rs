//! A view distribution follows the saved worksheet scope. The flow diagram
//! always describes the complete project, including withdrawn search records.
mod groups;
#[cfg(test)]
mod tests;
mod transfer;

use self::transfer::{Lane, Metric};
use super::*;
use gpui::{ClipboardItem, relative};

const PAGE: usize = 24;

struct Line {
    key: Option<&'static str>,
    label: String,
    item: String,
    reports: Vec<ReportId>,
    lane: Lane,
}

pub(super) struct Dashboard {
    column: Option<Column>,
    scope: String,
    lines: Vec<Line>,
    consistent: bool,
    page: usize,
    selected: Option<usize>,
    detail_page: usize,
}

fn columns<'a>(book: &'a Book, spec: &'a ViewSpec) -> impl Iterator<Item = Column> + 'a {
    spec.columns.iter().map(|v| v.0).filter(|col| match col {
        Column::Title => spec.group == Some(Column::Title),
        Column::Field(id) => book.field(*id).is_some_and(|f| !f.spec.hidden),
        _ => true,
    })
}

impl Dashboard {
    pub(super) fn distribution(
        book: &Book,
        rows: &[ResearchRow],
        spec: &ViewSpec,
        chosen: Option<Column>,
    ) -> Self {
        let col = chosen
            .or_else(|| spec.group.filter(|&g| columns(book, spec).any(|c| c == g)))
            .or_else(|| columns(book, spec).next())
            .unwrap_or(Column::Title);
        let label = book.label(col);
        let lines = groups::groups(rows, &book.fields, &book.cells, col)
            .into_iter()
            .map(|entries| {
                let row = &rows[entries[0]];
                let mut item = book.value(row, col);
                if item.is_empty() {
                    item = t("empty").into();
                } else if let Column::Field(id) = col
                    && matches!(
                        book.cells.get(&(row.latest.report, id)),
                        Some(Cell::Value(_))
                    )
                    && [t("empty"), t("na"), t("missing")].contains(&item.as_str())
                {
                    item = format!("\"{item}\"");
                }
                Line {
                    key: None,
                    label: label.clone(),
                    item,
                    lane: Lane::Detail,
                    reports: entries.into_iter().map(|i| rows[i].latest.report).collect(),
                }
            })
            .collect();
        Self {
            column: Some(col),
            scope: spec.name.clone(),
            lines,
            consistent: true,
            page: 0,
            selected: None,
            detail_page: 0,
        }
    }

    fn prisma(book: &Book) -> Self {
        let flow = book.review.flow(&book.rows);
        let consistent = flow.consistent();
        let mut lines = Vec::new();
        for (key, lane, reports) in [
            ("dash-records", Lane::Main, flow.records),
            ("dash-duplicates", Lane::Branch, flow.duplicates),
            ("dash-manual", Lane::Branch, flow.manual),
            ("dash-inactive", Lane::Branch, flow.inactive),
            ("dash-screened", Lane::Main, flow.screened),
            ("dash-pending", Lane::Branch, flow.first_pending),
            ("dash-rejected", Lane::Branch, flow.first_excluded),
            ("dash-sought", Lane::Main, flow.sought),
            ("dash-unavailable", Lane::Branch, flow.unavailable),
            ("dash-full-pending", Lane::Branch, flow.full_pending),
            ("dash-assessed", Lane::Main, flow.assessed),
            ("dash-full-rejected", Lane::Branch, flow.full_excluded),
            ("dash-included", Lane::Main, flow.included),
            ("dash-studies", Lane::Main, flow.studies),
        ] {
            lines.push(Line {
                key: Some(key),
                label: t(key).into(),
                item: String::new(),
                reports,
                lane,
            });
        }
        for (key, causes) in [
            ("dash-first-reason", flow.first_reasons),
            ("dash-full-reason", flow.full_reasons),
        ] {
            lines.extend(causes.into_iter().map(|(item, reports)| Line {
                key: Some(key),
                label: t(key).into(),
                item,
                reports,
                lane: Lane::Detail,
            }));
        }
        Self {
            column: None,
            scope: t("dash-project").into(),
            lines,
            consistent,
            page: 0,
            selected: None,
            detail_page: 0,
        }
    }

    fn clipboard(&self, book: &Book, diagram: bool) -> String {
        let metrics: Vec<_> = self
            .lines
            .iter()
            .map(|v| Metric {
                label: &v.label,
                item: &v.item,
                count: v.reports.len(),
                lane: v.lane,
            })
            .collect();
        if diagram {
            transfer::diagram(t("dash-diagram"), &metrics)
        } else {
            transfer::tsv(
                [
                    t("dash-name"),
                    t("dash-scope"),
                    t("dash-stage"),
                    t("value"),
                    t("dash-count"),
                ],
                book.project.spec.name(),
                &self.scope,
                &metrics,
            )
        }
    }
}

// Preserve occurrences: the same report can have a different search origin
// on every row. Paginate after selecting the exact kind of occurrence.
fn record_notes(book: &Book, duplicates: bool, start: usize) -> Vec<String> {
    book.review
        .batches
        .iter()
        .flat_map(|batch| batch.records.iter().map(move |r| (batch, r)))
        .filter(|(_, r)| !duplicates || r.duplicate)
        .skip(start)
        .take(PAGE)
        .map(|(batch, r)| {
            format!(
                "#{}   {}   {}   {}",
                batch.id,
                batch.spec.date,
                batch.spec.source,
                if r.duplicate {
                    &batch.spec.duplicate_reason
                } else {
                    ""
                }
            )
        })
        .collect()
}

impl Desk {
    fn chart(&self) -> Option<&Dashboard> {
        match &self.mode {
            Mode::Dashboard(d) => Some(d),
            Mode::Browse => self.dash_summary.as_ref(),
            _ => None,
        }
    }

    fn update_chart(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Dashboard)) {
        let chart = match &mut self.mode {
            Mode::Dashboard(d) => d.as_mut(),
            Mode::Browse => match self.dash_summary.as_mut() {
                Some(chart) => chart,
                None => return,
            },
            _ => return,
        };
        change(chart);
        self.data.message.clear();
        cx.notify();
    }

    fn switch_chart(&mut self, prisma: bool, col: Option<Column>, cx: &mut Context<Self>) {
        let Some(book) = self.data.book.as_ref() else {
            return;
        };
        let chart = if prisma {
            Dashboard::prisma(book)
        } else {
            let fallback = ViewSpec::new(t("table"), ViewKind::Table);
            Dashboard::distribution(
                book,
                &self.rows,
                self.active_view().map_or(&fallback, |v| &v.spec),
                col,
            )
        };
        if !prisma
            && col.is_some()
            && matches!(self.mode, Mode::Browse)
            && self.dash_summary.is_some()
        {
            self.dash_summary = Some(chart);
        } else {
            self.mode = Mode::Dashboard(Box::new(chart));
        }
        self.data.message.clear();
        self.error.clear();
        cx.notify();
    }

    pub(super) fn open_dashboard(&mut self, cx: &mut Context<Self>) {
        self.switch_chart(false, None, cx)
    }

    fn copy_chart(&mut self, diagram: bool, cx: &mut Context<Self>) {
        let (Some(book), Some(dash)) = (self.data.book.as_ref(), self.chart()) else {
            return;
        };
        if !dash.consistent || (diagram && dash.column.is_some()) {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(dash.clipboard(book, diagram)));
        self.data.message = t(if diagram {
            "dash-copied-svg"
        } else {
            "dash-copied"
        })
        .into();
        cx.notify();
    }

    pub(super) fn dashboard(&self, dash: &Dashboard, cx: &Context<Self>) -> Div {
        let Some(book) = &self.data.book else {
            return div();
        };
        let prisma = dash.column.is_none();
        let controls = h_flex()
            .gap_2()
            .flex_wrap()
            .child(
                button("distribution", t("dash-view"), cx, |d, _, cx| {
                    d.open_dashboard(cx)
                })
                .when(!prisma, |b| b.primary()),
            )
            .child(
                button("flow", t("dash-project"), cx, |d, _, cx| {
                    d.switch_chart(true, None, cx)
                })
                .when(prisma, |b| b.primary()),
            )
            .child(
                button("copy-summary", t("dash-copy"), cx, |d, _, cx| {
                    d.copy_chart(false, cx)
                })
                .disabled(!dash.consistent),
            )
            .when(prisma, |p| {
                p.child(
                    button("copy-chart", t("dash-copy-svg"), cx, |d, _, cx| {
                        d.copy_chart(true, cx)
                    })
                    .disabled(!dash.consistent),
                )
            })
            .when(matches!(self.mode, Mode::Dashboard(_)), |p| {
                p.child(back(cx))
            });
        let mut content = v_flex()
            .w_full()
            .gap_2()
            .when(matches!(self.mode, Mode::Dashboard(_)), |p| {
                p.child(heading(format!(
                    "{}   /   {}",
                    book.project.spec.name(),
                    t("dashboard")
                )))
            })
            .child(controls);
        if let Some(i) = dash.selected
            && let Some(line) = dash.lines.get(i)
        {
            return content.child(dash.details(book, line, cx));
        }
        if prisma {
            content = content.child(muted(t("dash-help")));
            if !dash.consistent {
                content = content.child(div().text_color(rgb(ERROR)).child(t("dash-imbalance")));
            }
        } else {
            let fallback = ViewSpec::new(t("table"), ViewKind::Table);
            let spec = self.active_view().map_or(&fallback, |v| &v.spec);
            let mut tabs = h_flex().gap_1().flex_wrap();
            for (i, col) in columns(book, spec).enumerate() {
                tabs = tabs.child(
                    button(("dash-col", i), book.label(col), cx, move |d, _, cx| {
                        d.switch_chart(false, Some(col), cx)
                    })
                    .when(Some(col) == dash.column, |b| b.primary()),
                );
            }
            if dash.column == Some(Column::Title) {
                tabs = tabs.child(muted(t("paper-title")));
            }
            content = content
                .child(muted(format!(
                    "{}   {} / {} {}   {}",
                    dash.scope,
                    self.rows.len(),
                    book.rows.len(),
                    t("works"),
                    spec.filter
                )))
                .child(tabs);
        }
        content.child(dash.totals(self.rows.len(), cx))
    }
}

impl Dashboard {
    fn pager(&self, count: usize, cx: &Context<Desk>) -> Div {
        let page = if self.selected.is_some() {
            self.detail_page
        } else {
            self.page
        };
        let pages = count.div_ceil(PAGE);
        let go = |page: usize| {
            move |d: &mut Desk, _w: &mut Window, cx: &mut Context<Desk>| {
                d.update_chart(cx, |chart| {
                    if chart.selected.is_some() {
                        chart.detail_page = page
                    } else {
                        chart.page = page
                    }
                });
            }
        };
        h_flex()
            .gap_2()
            .child(button("dash-prev", "<", cx, go(page.saturating_sub(1))).disabled(page == 0))
            .child(format!("{} / {pages}", page + 1))
            .child(button("dash-next", ">", cx, go(page + 1)).disabled(page + 1 >= pages))
    }

    fn totals(&self, view_size: usize, cx: &Context<Desk>) -> Div {
        let mut body = v_flex()
            .gap_1()
            .when(self.lines.is_empty(), |b| b.child(muted(t("none"))))
            .when(self.lines.len() > PAGE, |b| {
                b.child(self.pager(self.lines.len(), cx))
            });
        for (i, line) in self
            .lines
            .iter()
            .enumerate()
            .skip(self.page * PAGE)
            .take(PAGE)
        {
            let count = line.reports.len();
            let main = line.lane == Lane::Main;
            let value = self.column.is_some();
            let label = if value {
                line.item.clone()
            } else if line.item.is_empty() {
                line.label.clone()
            } else {
                format!("{}   {}", line.label, line.item)
            };
            let bar = if value {
                count as f32 / view_size.max(1) as f32
            } else {
                0.
            };
            let row = h_flex()
                .id(("dash-line", i))
                .h(px(31.))
                .w_full()
                .px_2()
                .gap_2()
                .rounded_md()
                .when(main, |d| {
                    d.bg(rgb(TINT))
                        .text_color(rgb(ACCENT))
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!main && !value, |d| {
                    d.pl_8().border_l_1().border_color(rgb(LINE))
                })
                .child(div().flex_1().min_w_0().truncate().child(label))
                .when(value, |d| {
                    d.child(
                        div()
                            .w(relative(0.38))
                            .h(px(7.))
                            .rounded_md()
                            .bg(rgb(TINT))
                            .child(div().h_full().w(relative(bar)).rounded_md().bg(rgb(ACCENT))),
                    )
                })
                .child(div().w(px(66.)).text_right().child(count.to_string()))
                .child(muted(if count > 0 { ">" } else { " " }))
                .when(count > 0, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(rgb(HOVER)))
                        .on_click(cx.listener(move |desk, _, _, cx| {
                            desk.update_chart(cx, |chart| {
                                chart.selected = Some(i);
                                chart.detail_page = 0;
                            })
                        }))
                });
            body = body.child(row);
        }
        body
    }

    fn details(&self, book: &Book, line: &Line, cx: &Context<Desk>) -> Div {
        let start = self.detail_page * PAGE;
        let sources = match line.key {
            Some("dash-records") => record_notes(book, false, start),
            Some("dash-duplicates") => record_notes(book, true, start),
            _ => Vec::new(),
        };
        let mut body = v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(button("totals", t("dash-totals"), cx, |d, _, cx| {
                        d.update_chart(cx, |chart| chart.selected = None)
                    }))
                    .child(format!(
                        "{}   {}   ({})",
                        line.label,
                        line.item,
                        line.reports.len()
                    )),
            )
            .when(line.key == Some("dash-studies"), |d| {
                d.child(muted(t("dash-study-help")))
            })
            .when(line.reports.len() > PAGE, |d| {
                d.child(self.pager(line.reports.len(), cx))
            });
        for (i, &id) in line.reports.iter().skip(start).take(PAGE).enumerate() {
            // The underlying book retains the report-ID order guaranteed by
            // ResearchStore::members, even when a view filters or sorts rows.
            let Ok(index) = book.rows.binary_search_by_key(&id, |r| r.latest.report) else {
                body = body.child(button(
                    ("dash-past", i),
                    format!("{}   {}", t("past"), id.citation_id()),
                    cx,
                    move |d, _, cx| d.run(Operation::History(id), cx),
                ));
                if let Some(note) = sources.get(i) {
                    body = body.child(muted(note.clone()));
                }
                continue;
            };
            let entry = book.rows[index].clone();
            let note = sources.get(i).cloned().or_else(|| {
                book.review
                    .current(&entry.latest)
                    .filter(|event| !event.value.study.is_empty())
                    .map(|event| format!("{}   {}", t("dash-study"), event.value.study))
            });
            body = body.child(
                v_flex()
                    .id(("dash-report", i))
                    .gap_1()
                    .py_1()
                    .px_2()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(div().text_color(rgb(ACCENT)).child(entry.title.clone()))
                    .children(note.map(muted))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .on_click(cx.listener(move |d, _, w, cx| d.open_screen(entry.clone(), w, cx))),
            );
        }
        body
    }
}
