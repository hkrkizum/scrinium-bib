//! Standalone style manager. Rendering consumes only the latest accepted output.

mod catalog;
mod check;
mod controls;
mod lists;
mod presentation;
pub(super) mod preview;
#[cfg(test)]
mod tests;

use crate::ui::theme::rgb;
use gpui::{Context, Div, Entity, FontWeight, SharedString, Window, div, prelude::*, px};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Input,
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
};
use reference_citation::catalog::StyleInfo;

use self::presentation::Layout;
pub(super) use self::presentation::short;
use super::{
    contract::{Action, Filters, Manager, Output, Source},
    text::label,
};
use crate::ui::theme::ACCENT;

const INK: u32 = 0x1c303f;
const MUTED: u32 = 0x566976;
const LINE: u32 = 0xdce3e8;
const TINT: u32 = crate::ui::theme::TINT;
const PAPER: u32 = 0xffffff;
const CANVAS: u32 = 0xf5f8fa;
const WARNING: u32 = 0x935319;

fn caption(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(MUTED))
        .child(text.into())
}

fn strong(text: impl Into<SharedString>) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(text.into())
}

fn action(key: &'static str, command: Action, cx: &Context<Manager>) -> Button {
    Button::new(key)
        .small()
        .accessibility_label(label(key))
        .on_click(cx.listener(move |this, _, window, cx| this.act(command.clone(), window, cx)))
}

fn option(
    manager: &Entity<Manager>,
    title: impl Into<SharedString>,
    command: Action,
) -> PopupMenuItem {
    let manager = manager.clone();
    PopupMenuItem::new(title).on_click(move |_, window, cx| {
        manager.update(cx, |this, cx| this.act(command.clone(), window, cx))
    })
}

fn picker(
    button: Button,
    choices: Vec<(String, Action, bool)>,
    cx: &Context<Manager>,
) -> impl IntoElement + use<> {
    let manager = cx.entity();
    button
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, _, _| {
            menu = menu.min_w(px(160.)).max_h(px(300.)).scrollable(true);
            for (title, command, selected) in &choices {
                menu =
                    menu.item(option(&manager, title.clone(), command.clone()).checked(*selected));
            }
            menu
        })
}

impl Manager {
    fn info(&self, id: &str) -> Option<&StyleInfo> {
        self.catalog.as_ref()?.get(id)
    }

    fn header(&self, cx: &Context<Self>) -> Div {
        let default = self
            .info(&self.default_id)
            .map(|item| item.title.as_str())
            .unwrap_or(&self.default_id);
        h_flex()
            .h(px(53.))
            .flex_none()
            .px_4()
            .gap_2()
            .bg(rgb(PAPER))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(div().text_color(rgb(ACCENT)).child(IconName::BookMarked))
            .child(
                strong(label("style-manager"))
                    .text_size(px(19.))
                    .flex_none(),
            )
            .child(div().w(px(10.)))
            .child(caption(label("style-default")).flex_none())
            .child(
                div()
                    .truncate()
                    .flex_1()
                    .min_w_0()
                    .child(default.to_owned()),
            )
            .when(self.plan.is_none() && self.editor.is_none(), |bar| {
                bar.child(
                    Button::new("sync-title")
                        .small()
                        .outline()
                        .label(label("sync-title"))
                        .disabled(self.busy)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.manage_updates(window, cx)),
                        ),
                )
                .child(
                    action("style-browse", Action::Browse, cx)
                        .outline()
                        .disabled(self.busy || self.catalog.is_none())
                        .label(label("style-browse")),
                )
                .child(
                    action("style-example", Action::FindExample, cx)
                        .outline()
                        .disabled(self.busy || self.works.is_empty())
                        .label(label("style-example")),
                )
                .child(
                    action("style-edit-template", Action::EditStyle, cx)
                        .primary()
                        .disabled(self.busy || self.preview.is_none())
                        .label(label("style-edit-template")),
                )
                .child(
                    action("style-journals", Action::Journals, cx)
                        .outline()
                        .disabled(self.busy)
                        .label(label("style-journals")),
                )
            })
            .when(self.busy, |bar| {
                bar.child(gpui_kit::component::spinner::Spinner::new())
            })
            .child(
                Button::new("style-close")
                    .small()
                    .accessibility_label(label("style-close"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.allow_close(window, cx) {
                            crate::ui::dock::close(window, cx);
                        }
                    }))
                    .ghost()
                    .icon(IconName::X)
                    .tooltip(label("style-close"))
                    .disabled(self.busy),
            )
    }
}

impl Render for Manager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = Layout::new(f32::from(
            crate::ui::dock::pane_bounds(window, cx.entity_id(), cx).1,
        ));
        if self.list_mode {
            return self.list_editor(layout, cx);
        }
        let duplicating =
            window.use_keyed_state(format!("style-duplicate-{}", self.selected), cx, |_, _| {
                false
            });
        let duplicate = *duplicating.read(cx) && self.plan.is_none() && self.editor.is_none();
        v_flex()
            .size_full()
            .bg(rgb(CANVAS))
            .text_color(rgb(INK))
            .text_sm()
            .child(self.header(cx))
            .child(
                h_flex()
                    .w_full()
                    .min_h_0()
                    .flex_1()
                    .items_stretch()
                    .child(if self.editor.is_some() {
                        self.editor_panel(cx)
                    } else {
                        self.sidebar(layout, cx)
                    })
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .p_3()
                            .gap_2()
                            .when(duplicate, |body| {
                                body.child(self.duplicate_bar(&duplicating, cx))
                            })
                            .when(self.editor.is_none(), |body| {
                                body.child(self.preview_controls(cx))
                            })
                            .child(self.previews(layout, cx))
                            .child(caption(label("style-static")).flex_none()),
                    ),
            )
            .child(self.feedback())
            .child(self.footer(duplicating, cx))
    }
}

impl Manager {
    fn feedback(&self) -> Div {
        div()
            .flex_none()
            .w_full()
            .when(!self.status.is_empty(), |body| {
                body.child(
                    div()
                        .id("style-status")
                        .w_full()
                        .flex_none()
                        .max_h(px(68.))
                        .overflow_y_scroll()
                        .bg(rgb(0xfff6e9))
                        .px_4()
                        .py_1()
                        .text_color(rgb(WARNING))
                        .child(gpui_kit::base::SelectableText::new(
                            "style-message",
                            self.status.clone(),
                        )),
                )
            })
    }
}
