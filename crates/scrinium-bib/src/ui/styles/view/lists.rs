//! The citation list and output manager share a draft, dirty guard and preview.
//! Keep the editable occurrences visible separately from formatted entries.
use super::*;
use gpui::uniform_list;
use std::ops::Range;

impl Manager {
    pub(super) fn list_header(&self, cx: &Context<Self>) -> Div {
        let name = self
            .runtime
            .paper
            .as_ref()
            .map(|paper| paper.name.as_str())
            .or_else(|| self.runtime.batch.as_ref().map(|source| source.name()))
            .unwrap_or(label("paper-untitled"));
        h_flex()
            .h(px(53.))
            .flex_none()
            .px_4()
            .gap_2()
            .bg(rgb(PAPER))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(div().text_color(rgb(ACCENT)).child(IconName::BookOpen))
            .child(strong(label("paper-open")).text_size(px(19.)).flex_none())
            .child(strong(name.to_owned()).flex_1().min_w_0().truncate())
            .when(self.dirty(), |bar| {
                bar.child(caption(label("paper-dirty")).text_color(rgb(WARNING)))
            })
            .when(self.busy, |bar| {
                bar.child(gpui_kit::component::spinner::Spinner::new())
            })
            .child(
                action("paper-library", Action::Papers, cx)
                    .label(label("paper-library"))
                    .primary()
                    .disabled(self.busy || self.catalog.is_none()),
            )
            .child(
                Button::new("paper-style-manager")
                    .small()
                    .outline()
                    .label(label("styles-header"))
                    .disabled(self.busy)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.switch_mode(false, window, cx)),
                    ),
            )
            .child(
                Button::new("style-close")
                    .small()
                    .ghost()
                    .icon(IconName::X)
                    .tooltip(label("style-close"))
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.allow_close(window, cx) {
                            crate::ui::dock::close(window, cx);
                        }
                    })),
            )
    }

    fn list_row(&self, index: usize, cx: &Context<Self>) -> Option<Div> {
        let work = self.works.get(index)?;
        let page = self.pages.get(index)?;
        let position = self.sites.range(..=index).count() + 1;
        let mut details = format!(
            "{} {position}   @{}",
            label("site-position"),
            work.citation_key.as_str()
        );
        if !page.is_empty() {
            details.push_str(&format!("   {} {page}", label("style-locator")));
        }
        let active = index == self.item;
        Some(
            v_flex()
                .h(px(60.))
                .w_full()
                .px_3()
                .justify_center()
                .bg(rgb(if active { TINT } else { PAPER }))
                .border_b_1()
                .border_color(rgb(LINE))
                .child(
                    v_flex()
                        .id(("paper-row", index))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(Action::Item(index), window, cx)
                        }))
                        .child(caption(details).truncate().text_color(rgb(if active {
                            ACCENT
                        } else {
                            MUTED
                        })))
                        .child(
                            strong(format!(
                                "{}.  {}",
                                index + 1,
                                scrinium_model::form::single_line(&work.bibliography.title)
                            ))
                            .truncate(),
                        ),
                ),
        )
    }

    fn list_entries(&self, layout: Layout, cx: &Context<Self>) -> Div {
        let count = if self.sample { 0 } else { self.works.len() };
        v_flex()
            .w(px(layout.sidebar))
            .min_h_0()
            .flex_none()
            .bg(rgb(PAPER))
            .border_r_1()
            .border_color(rgb(LINE))
            .child(
                h_flex()
                    .px_3()
                    .h(px(45.))
                    .gap_2()
                    .flex_none()
                    .child(
                        self.sidebar
                            .order
                            .header(
                                "paper-sidebar-order",
                                format!("{}  {count}", label("style-order")),
                            )
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sidebar.order.toggle();
                                cx.notify();
                            })),
                    )
                    .when(self.runtime.batch.is_none(), |row| {
                        row.child(
                            action("paper-append", Action::AppendSelection, cx)
                                .outline()
                                .label(label("paper-append"))
                                .tooltip(label("paper-append-help"))
                                .disabled(self.busy),
                        )
                    }),
            )
            .when(self.sidebar.order.is_open(), |sidebar| {
                sidebar
                    .child(
                        uniform_list(
                            ("citation-list-rows", count),
                            count,
                            cx.processor(|this, range: Range<usize>, _, cx| {
                                range
                                    .filter_map(|n| this.list_row(n, cx))
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&self.sidebar.order_scroll)
                        .flex_1()
                        .min_h_0()
                        .w_full(),
                    )
                    .child(caption(label("paper-site-help")).px_3().py_2())
            })
    }

    fn list_style(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let title = self
            .info(&self.selected)
            .map(|style| style.title.as_str())
            .unwrap_or(&self.selected);
        let button = Button::new("paper-style")
            .small()
            .outline()
            .label(short(title, 25))
            .tooltip(title.to_owned());
        if self.busy {
            return button.disabled(true).into_any_element();
        }
        let choices = self
            .catalog
            .iter()
            .flat_map(|catalog| catalog.styles())
            .map(|style| {
                (
                    style.title.clone(),
                    Action::Select(style.id.clone()),
                    style.id == self.selected,
                )
            })
            .collect();
        picker(button, choices, cx).into_any_element()
    }

    pub(super) fn list_editor(&self, layout: Layout, cx: &Context<Self>) -> Div {
        let disabled = self.busy || self.sample || self.works.is_empty() || self.stale(cx);
        let body = v_flex().flex_1().min_w_0().min_h_0().p_3().gap_2();
        let body = if self.sample || self.works.is_empty() {
            body.justify_center()
                .items_center()
                .child(strong(label("paper-start")))
                .child(caption(label("paper-sample")))
                .child(
                    action("paper-open", Action::Papers, cx)
                        .label(label("paper-heading"))
                        .outline()
                        .disabled(self.busy || self.catalog.is_none()),
                )
        } else {
            body.child(
                h_flex()
                    .gap_2()
                    .flex_none()
                    .child(self.list_style(cx))
                    .child(self.language(cx))
                    .child(div().flex_1())
                    .child(
                        action("style-reload", Action::Reload, cx)
                            .ghost()
                            .icon(IconName::RotateCcw)
                            .label(label("style-reload"))
                            .disabled(self.busy),
                    ),
            )
            .child(self.order(cx))
            .child(self.previews(layout, cx))
        };
        v_flex()
            .size_full()
            .bg(rgb(CANVAS))
            .text_color(rgb(INK))
            .text_sm()
            .child(self.list_header(cx))
            .child(
                h_flex()
                    .items_stretch()
                    .w_full()
                    .min_h_0()
                    .flex_1()
                    .child(self.list_entries(layout, cx))
                    .child(body),
            )
            .child(self.feedback())
            .child(
                h_flex()
                    .h(px(54.))
                    .flex_none()
                    .px_4()
                    .gap_2()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(PAPER))
                    .child(
                        Button::new("paper-to-project")
                            .small()
                            .outline()
                            .label(label("paper-to-project"))
                            .disabled(disabled)
                            .on_click(cx.listener(|this, _, window, cx| this.transfer(window, cx))),
                    )
                    .child(div().flex_1())
                    .when(!self.sample, |bar| {
                        bar.child(
                            action("quarto-open", Action::Quarto, cx)
                                .outline()
                                .label(label("quarto-open"))
                                .disabled(disabled),
                        )
                        .child(self.output_menu(false, cx))
                        .child(self.output_menu(true, cx))
                    }),
            )
    }
}
