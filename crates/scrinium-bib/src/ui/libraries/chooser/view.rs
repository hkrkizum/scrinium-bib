//! Library chooser controls. All actions remain reachable via a manual path.

use gpui::{Div, FontWeight};
use gpui_kit::{
    assets::IconName,
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Input,
        spinner::Spinner,
        v_flex,
    },
};

use super::*;
use crate::ui::theme::ACCENT;

const LINE: u32 = 0xdce3e8;
const MUTED: u32 = 0x566976;

impl Chooser {
    fn tabs(&self, cx: &Context<Self>) -> Div {
        let choices = [
            (Mode::Open, "library-open"),
            (Mode::Create, "library-create"),
            (Mode::Relocate, "library-relocate"),
        ];
        h_flex().gap_2().children(
            choices
                .into_iter()
                .filter(|(mode, _)| *mode != Mode::Relocate || self.current.is_some())
                .map(|(mode, key)| {
                    let active = mode == self.mode;
                    Button::new(key)
                        .label(label(key))
                        .aria_selected(active)
                        .map(|b| if active { b.primary() } else { b.ghost() })
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.select(mode, window, cx)),
                        )
                }),
        )
    }

    fn form(&self, cx: &Context<Self>) -> Div {
        let (hint, submit) = match self.mode {
            Mode::Open if self.current.is_some() => ("library-open-hint", "library-switch"),
            Mode::Open => ("library-open-hint", "library-open-now"),
            Mode::Create => ("library-create-hint", "library-create-now"),
            Mode::Relocate => ("library-relocate-hint", "library-relocate-now"),
        };
        let name = label(if self.mode == Mode::Relocate {
            "library-folder"
        } else {
            "library-path"
        });
        v_flex()
            .gap_3()
            .w_full()
            .rounded_lg()
            .bg(rgb(0xffffff))
            .p_4()
            .child(self.tabs(cx))
            .child(div().text_sm().text_color(rgb(MUTED)).child(label(hint)))
            .child(div().text_sm().child(name))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.path).aria_label(name)),
                    )
                    .child(
                        Button::new("library-browse")
                            .outline()
                            .icon(IconName::FolderOpen)
                            .label(label("library-browse"))
                            .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                    ),
            )
            .when_some(self.copy.as_ref(), |form, report| {
                let counts = format!(
                    "{} {}    {} {}    {} {}    {} {}",
                    label("library-work-count"),
                    report.works,
                    label("library-managed-count"),
                    report.managed,
                    label("library-link-count"),
                    report.external,
                    label("library-missing-count"),
                    report.missing
                );
                form.child(
                    v_flex()
                        .gap_1()
                        .text_sm()
                        .text_color(rgb(ACCENT))
                        .child(label("library-copied"))
                        .child(counts),
                )
            })
            .when_some(self.error, |form, key| {
                form.child(
                    div()
                        .text_sm()
                        .text_color(rgb(crate::ui::theme::ERROR))
                        .child(label(key)),
                )
            })
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .when(self.current.is_some(), |d| {
                                d.child(label("library-switch-hint"))
                            }),
                    )
                    .child(
                        Button::new(submit)
                            .primary()
                            .label(label(submit))
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            )
    }

    fn recent(&self, cx: &Context<Self>) -> Div {
        v_flex()
            .w_full()
            .gap_1()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .pb_1()
                    .child(label("library-recent")),
            )
            .children(
                self.recent
                    .iter()
                    .cloned()
                    .enumerate()
                    .map(|(index, path)| {
                        let name = path.display().to_string();
                        h_flex()
                            .w_full()
                            .gap_2()
                            .py_1()
                            .border_b_1()
                            .border_color(rgb(LINE))
                            .child(div().flex_1().min_w_0().text_sm().child(name))
                            .child(
                                Button::new(("library-recent", index))
                                    .small()
                                    .outline()
                                    .label(label(if self.current.is_some() {
                                        "library-switch"
                                    } else {
                                        "library-open-now"
                                    }))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.mode = Mode::Open;
                                        this.set_path(&path, window, cx);
                                        if this.error.is_none() {
                                            this.submit(window, cx);
                                        }
                                    })),
                            )
                    }),
            )
    }
}

impl Render for Chooser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .p_5()
            .gap_4()
            .bg(rgb(0xf5f8fa))
            .text_color(rgb(0x1c303f))
            .text_size(px(14.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(21.))
                    .child(title(self.owner.is_none())),
            )
            .when_some(self.current.clone(), |panel, current| {
                panel.child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(ACCENT))
                                .child(label("library-current")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .child(current.display().to_string()),
                        )
                        .child(
                            Button::new("library-reveal")
                                .small()
                                .outline()
                                .icon(IconName::FolderOpen)
                                .label(label("library-reveal"))
                                .on_click(move |_, _, cx| cx.reveal_path(&current)),
                        ),
                )
            })
            .when(self.busy, |panel| {
                panel.child(
                    h_flex()
                        .gap_2()
                        .flex_1()
                        .justify_center()
                        .child(Spinner::new().small())
                        .child(label(if self.mode == Mode::Relocate {
                            "library-copying"
                        } else {
                            "library-working"
                        })),
                )
            })
            .when(!self.busy, |panel| {
                panel.child(
                    v_flex()
                        .id("library-content")
                        .overflow_y_scroll()
                        .min_h_0()
                        .flex_1()
                        .gap_4()
                        .pr_1()
                        .child(self.form(cx).flex_shrink_0())
                        .when(!self.recent.is_empty(), |content| {
                            content.child(self.recent(cx).flex_shrink_0())
                        }),
                )
            })
    }
}
