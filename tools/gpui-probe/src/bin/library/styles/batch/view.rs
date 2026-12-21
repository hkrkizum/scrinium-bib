//! Present the two independent ways to construct an output batch.
use std::ops::Range;

use gpui::{Context, Div, FontWeight, Window, div, prelude::*, px, rgb, uniform_list};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use reference_application::{PdfFilter, SearchSort};
use reference_domain::LabelKind;

use super::{Picker, Target, text};
use crate::{form::single_line, label, view::ACCENT};

const MUTED: u32 = 0x566976;
const LINE: u32 = 0xdce3e8;

fn caption(value: impl Into<gpui::SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(MUTED))
        .child(value.into())
}

impl Picker {
    fn inherited(&self, saved: bool) -> String {
        if saved {
            self.scope.as_ref().map_or_else(
                || label("all-works").into(),
                |scope| {
                    let kind = match scope.kind {
                        LabelKind::Tag => "tags",
                        LabelKind::Collection => "collections",
                    };
                    format!("{}  {}", label(kind), scope.name)
                },
            )
        } else if self.query.term.is_empty() {
            text("batch-unfiltered").into()
        } else {
            format!(
                "{}  {}",
                label(self.query.field.labels().0),
                single_line(&self.query.term)
            )
        }
    }

    fn row(&self, saved: bool, index: usize, cx: &Context<Self>) -> Option<Div> {
        let target = self.targets(saved).get(index)?;
        let (id, hint) = match target {
            Target::Saved(name, expr) => ("batch-query", format!("{name}\n{expr}")),
            Target::Collection(item) => ("batch-collection", item.name.clone()),
        };
        Some(
            div().h(px(36.)).p_1().child(
                Button::new((id, index))
                    .small()
                    .ghost()
                    .w_full()
                    .justify_start()
                    .child(div().min_w_0().truncate().child(target.name().to_owned()))
                    .accessibility_label(target.name().to_owned())
                    .tooltip(hint)
                    .disabled(self.busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose(saved, index, window, cx)
                    })),
            ),
        )
    }

    fn column(&self, saved: bool, cx: &Context<Self>) -> Div {
        let (id, section, hint, empty) = if saved {
            (
                "batch-saved",
                "saved-searches",
                "batch-scope",
                self.saved_status,
            )
        } else {
            (
                "batch-groups",
                "collections",
                "batch-text",
                "batch-no-collections",
            )
        };
        let count = self.targets(saved).len();
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label(section)),
            )
            .child(caption(text(hint)))
            .child(
                caption(self.inherited(saved))
                    .truncate()
                    .text_color(rgb(ACCENT)),
            )
            .child(
                v_flex()
                    .h(px(184.))
                    .border_1()
                    .border_color(rgb(LINE))
                    .rounded_md()
                    .overflow_hidden()
                    .when(count == 0, |panel| panel.child(caption(text(empty)).p_3()))
                    .when(count > 0, |panel| {
                        panel.child(
                            uniform_list(
                                id,
                                count,
                                cx.processor(move |this, range: Range<usize>, _, cx| {
                                    range
                                        .filter_map(|index| this.row(saved, index, cx))
                                        .collect::<Vec<_>>()
                                }),
                            )
                            .size_full(),
                        )
                    }),
            )
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pdf = label(match self.query.pdf {
            PdfFilter::All => "pdf-all",
            PdfFilter::With => "pdf-with",
            PdfFilter::Without => "pdf-without",
        });
        let sort = label(match self.query.sort {
            SearchSort::Registration => "registered-order",
            SearchSort::Title => "title-order",
            SearchSort::YearDescending => "year-order",
        });
        v_flex()
            .w_full()
            .gap_3()
            .text_size(px(14.))
            .child(div().child(text("batch-hint")))
            .child(
                h_flex()
                    .gap_3()
                    .child(caption(text("batch-order")))
                    .child(pdf)
                    .child(sort)
                    .child(div().flex_1())
                    .child(caption(text("batch-bound"))),
            )
            .child(
                h_flex()
                    .items_start()
                    .gap_4()
                    .child(self.column(false, cx))
                    .child(self.column(true, cx)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(13.))
                            .when(self.busy, |status| status.child(text("batch-searching")))
                            .when_some(self.failure, |status, key| {
                                status.text_color(rgb(crate::view::ERROR)).child(text(key))
                            }),
                    )
                    .child(
                        Button::new("batch-cancel")
                            .outline()
                            .label(label("cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}
