//! Select the active projection and coordinate refreshes across sibling views.
use super::projection::PAGE;
use super::*;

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
        if let Some(condition) = spec.condition {
            tools = tools.child(muted(format!(
                "{}   {} = {}",
                t("filtered"),
                book.label(condition.column()),
                Book::condition_label(condition)
            )));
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
