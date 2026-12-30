//! Inline preview and clipboard actions share one immutable rendering.
use super::{LibraryView, Output, trial};
use crate::{
    styles::{
        label,
        text::warning,
        view::{preview::output_block, short},
    },
    theme::rgb,
    view::{ACCENT, ERROR, TINT},
};
use gpui::{Context, Div, FontWeight, div, prelude::*, px};
use gpui_kit::{
    assets::IconName,
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
};

impl LibraryView {
    fn preview_styles(&self, name: &str, cx: &Context<Self>) -> impl IntoElement + use<> {
        let owner = cx.entity();
        Button::new("detail-output-change")
            .small()
            .outline()
            .w_full()
            .justify_between()
            .label(short(name, 32))
            .tooltip(name.to_owned())
            .accessibility_label(format!("{}  {name}", label("detail-output-change")))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, cx| {
                let main = owner.read(cx);
                let detail = &main.style_session.detail;
                let Some(Ok(answer)) = &detail.answer else {
                    return menu;
                };
                let base = main.style_choice();
                let selected = detail.trial.as_ref().unwrap_or(&base);
                menu = menu
                    .min_w(px(260.))
                    .max_w(px(480.))
                    .max_h(px(345.))
                    .scrollable(true);
                if detail.trial.is_some() {
                    let owner = owner.clone();
                    menu = menu
                        .item(PopupMenuItem::new(label("detail-output-follow")).on_click(
                            move |_, _, cx| {
                                owner.update(cx, |this, cx| {
                                    this.style_session.detail.follow_manager();
                                    cx.notify();
                                });
                            },
                        ))
                        .separator();
                }
                for (id, title) in &answer.styles {
                    let owner = owner.clone();
                    let choice = (id != &base.id).then(|| trial(&base, id, title));
                    menu = menu.item(
                        PopupMenuItem::new(short(title, 52))
                            .checked(selected.id == *id)
                            .on_click(move |_, _, cx| {
                                owner.update(cx, |this, cx| {
                                    this.style_session.detail.trial = choice.clone();
                                    this.style_session.detail.invalidate();
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            })
    }

    pub(crate) fn detail_output(&self, cx: &Context<Self>) -> Div {
        let detail = &self.style_session.detail;
        let serial = detail.serial;
        let mode = if detail.trial.is_some() {
            "detail-output-local"
        } else if self.style_session.once.is_some() {
            "detail-output-once"
        } else {
            "style-default"
        };
        let mut panel = v_flex()
            .id(("detail-output-body", serial))
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_y_scroll()
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .flex_none()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label("style-manager")),
                    )
                    .child(
                        Button::new("detail-styles")
                            .small()
                            .ghost()
                            .label(label("styles-header"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_style_manager(window, cx)
                            })),
                    ),
            );
        let Some(answer) = &detail.answer else {
            return div()
                .flex_1()
                .min_h_0()
                .child(panel.child(label("style-pending")));
        };
        if let (Ok(answer), Some(key)) = (answer, &detail.request) {
            let choice = &key.choice;
            let name = answer
                .styles
                .iter()
                .find(|(id, _)| *id == choice.id)
                .map(|(_, name)| name.as_str())
                .unwrap_or_else(|| {
                    if choice.title.is_empty() {
                        &choice.id
                    } else {
                        &choice.title
                    }
                });
            let locale = if choice.locale.is_empty() {
                label("style-auto")
            } else {
                &choice.locale
            };
            panel = panel.child(self.preview_styles(name, cx)).child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(ACCENT))
                    .child(format!(
                        "{}   /   {}  {locale}",
                        label(mode),
                        label("style-locale")
                    )),
            );
        }
        let result = answer
            .as_ref()
            .map_err(|s| *s)
            .and_then(|answer| answer.rendered.as_ref().map_err(|s| *s));
        match result {
            Ok(rendered) => {
                for (key, caption, which, entries) in [
                    (
                        "style-citation",
                        "style-copy-citation",
                        Output::Citation,
                        &rendered.citations,
                    ),
                    (
                        "style-bibliography",
                        "style-copy-bibliography",
                        Output::Bibliography,
                        &rendered.bibliography,
                    ),
                ] {
                    let copy = Button::new(caption)
                        .small()
                        .ghost()
                        .icon(IconName::Copy)
                        .label(label("style-copy"))
                        .accessibility_label(label(caption))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.copy_displayed(serial, which, cx)
                        }));
                    panel = panel.child(
                        div()
                            .flex_none()
                            .w_full()
                            .rounded_md()
                            .bg(rgb(TINT))
                            .p_3()
                            .child(output_block(key, entries, Some(copy))),
                    );
                }
                panel = panel
                    .when_some(detail.notice, |d, notice| {
                        d.child(div().text_color(rgb(ACCENT)).child(label(notice)))
                    })
                    .child(div().text_size(px(13.)).child(label("detail-output-scope")));
                if !rendered.warnings.is_empty() {
                    panel = panel.child(
                        v_flex()
                            .flex_none()
                            .gap_1()
                            .text_size(px(13.))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(label("style-warnings")),
                            )
                            .children(
                                rendered
                                    .warnings
                                    .iter()
                                    .map(|note| div().child(warning(&note.message))),
                            ),
                    );
                }
            }
            Err(reason) => {
                panel = panel
                    .child(div().text_color(rgb(ERROR)).child(label(reason)))
                    .child(
                        Button::new("detail-output-retry")
                            .small()
                            .outline()
                            .label(label("detail-output-retry"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.style_session.detail.invalidate();
                                cx.notify();
                            })),
                    );
            }
        }
        v_flex().flex_1().min_h_0().min_w_0().child(panel)
    }
}
