//! Settings for the style being compared. Nothing is written from this panel.

mod controls;
mod examples;
#[cfg(test)]
mod examples_test;
mod model;
mod types;

use std::collections::BTreeMap;

use crate::ui::theme::rgb;
use gpui::{App, Context, Div, Entity, FontWeight, Window, div, prelude::*, px};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
};
use reference_citation::{
    editor::Options,
    layout::{self, Layouts},
};

use self::model::{Edit, Field, History, PAGE_RANGES, State, Tab, label};
use super::contract::{Action, Manager};
use crate::ui::theme::ACCENT;

const LINE: u32 = 0xdce3e8;
const MUTED: u32 = 0x566976;
const ERROR: u32 = crate::ui::theme::ERROR;
type Inputs = BTreeMap<Field, Entity<InputState>>;

pub(super) fn example_error(error: reference_citation::Error) -> String {
    match error {
        reference_citation::Error::Invalid(message)
            if message == "Style produced empty text"
                || message.ends_with("(Style produced empty text)") =>
        {
            label("example-empty").into()
        }
        reference_citation::Error::Invalid(message)
            if message.starts_with("Only disabled fields in layout for ") =>
        {
            label("example-disabled").into()
        }
        error => format!("{} {error}", label("compare")),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Example {
    kind: &'static str,
    sparse: bool,
}

pub(super) struct Draft {
    history: History,
    inputs: Inputs,
    fields_scroll: gpui::ScrollHandle,
}

fn controls(state: &State, window: &mut Window, cx: &mut Context<Manager>) -> Inputs {
    [
        Field::Prefix,
        Field::Suffix,
        Field::Delimiter,
        Field::Minimum,
        Field::First,
    ]
    .into_iter()
    .filter_map(|field| {
        let value = state.text(field)?.to_owned();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(value)
                .validate(|next, _| next.chars().count() <= 256)
        });
        cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
            let Some(draft) = this.editor.as_mut() else {
                return;
            };
            // Do not apply a delayed event to a newly selected type or field.
            if this.busy || draft.inputs.get(&field) != Some(&input) {
                return;
            }
            match event {
                InputEvent::Blur => draft.history.typing = None,
                InputEvent::Change if !input.read(cx).is_composing() => {
                    if draft
                        .history
                        .edit(Edit::Text(field, input.read(cx).value().to_string()))
                    {
                        this.preview = None;
                        this.status.clear();
                    }
                    cx.notify();
                }
                _ => {}
            }
        })
        .detach();
        Some((field, input))
    })
    .collect()
}

impl Draft {
    pub(super) fn changed(&self) -> bool {
        self.history.changed()
    }

    pub(super) fn example(&self) -> Option<Example> {
        self.history.example()
    }

    pub(super) fn new(
        options: Options,
        layouts: Layouts,
        window: &mut Window,
        cx: &mut Context<Manager>,
    ) -> Self {
        let history = History::new(options, layouts);
        let inputs = controls(&history.current, window, cx);
        Self {
            history,
            inputs,
            fields_scroll: gpui::ScrollHandle::new(),
        }
    }

    fn composing(&self, cx: &App) -> bool {
        self.inputs
            .values()
            .any(|input| input.read(cx).is_composing())
    }

    pub(super) fn values(&self, cx: &App) -> Result<(Options, Layouts), String> {
        if self.composing(cx) {
            return Err(label("composing").into());
        }
        self.history.current.values()
    }
}

fn note(text: impl Into<gpui::SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(MUTED))
        .child(text.into())
}

fn heading(key: &str) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(ACCENT))
        .child(label(key))
}

fn command(key: &'static str, edit: Edit, cx: &Context<Manager>) -> Button {
    Button::new(key)
        .small()
        .outline()
        .accessibility_label(label(key))
        .label(label(key))
        .on_click(
            cx.listener(move |this, _, window, cx| this.update_draft(edit.clone(), window, cx)),
        )
}

impl Manager {
    fn update_draft(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.editor.as_mut() else {
            return;
        };
        if self.busy || draft.composing(cx) {
            return;
        }
        let previous = draft.example();
        if draft.history.edit(edit) {
            self.preview = None;
            self.status.clear();
        }
        // Rebuild on discrete operations only. Undo and field changes must not
        // inherit focused text, IME state or an input's previous undo stack.
        draft.inputs = controls(&draft.history.current, window, cx);
        let state = &draft.history.current;
        if state.tab == Tab::Custom && !state.slots().is_empty() {
            draft.fields_scroll.scroll_to_item(state.index);
        }
        if draft.example() != previous {
            // A comparison for another type must never enable Save here.
            self.preview = None;
            self.comparison = None;
            self.plan = None;
            self.status.clear();
            if draft.history.changed() && draft.values(cx).is_ok() {
                self.compare(cx);
            } else {
                self.refresh(cx);
            }
        }
        cx.notify();
    }

    pub(super) fn editor_panel(&self, cx: &Context<Self>) -> Div {
        let Some(draft) = &self.editor else {
            return div();
        };
        let history = &draft.history;
        let state = &history.current;
        let mut tabs = h_flex().flex_none().gap_1().w_full();
        for (key, tab) in [
            ("citation", Tab::Citation),
            ("list", Tab::List),
            ("custom", Tab::Custom),
        ] {
            tabs = tabs.child(
                command(key, Edit::Tab(tab), cx)
                    .disabled(self.busy)
                    .when(tab == state.tab, |b| b.primary())
                    .flex_1(),
            );
        }
        let header = v_flex()
            .flex_none()
            .gap_2()
            .p_3()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label("edit")),
                    )
                    .child(
                        command("undo", Edit::Undo, cx)
                            .ghost()
                            .icon(IconName::RotateCcw)
                            .disabled(self.busy || !history.can_undo()),
                    )
                    .child(
                        command("reset", Edit::Reset, cx)
                            .ghost()
                            .tooltip(label("reset-tip"))
                            .disabled(self.busy || !history.changed()),
                    ),
            )
            .child(tabs);
        let feedback = if draft.composing(cx) {
            Some(label("composing").into())
        } else {
            state.validated_options().err()
        };
        let tip = if !history.changed() {
            "baseline"
        } else if self.preview.is_some() {
            "verified"
        } else {
            "pending"
        };
        let footer = v_flex()
            .flex_none()
            .gap_2()
            .p_3()
            .border_t_1()
            .border_color(rgb(LINE))
            .child(
                note(feedback.clone().unwrap_or_else(|| label(tip).into()))
                    .when(feedback.is_some(), |msg| msg.text_color(rgb(ERROR))),
            )
            .child(
                Button::new("style-edit-compare")
                    .small()
                    .primary()
                    .w_full()
                    .label(label("compare"))
                    .disabled(self.busy || feedback.is_some())
                    .on_click(
                        cx.listener(|this, _, window, cx| this.act(Action::Compare, window, cx)),
                    ),
            );
        v_flex()
            .w(px(346.))
            .flex_none()
            .min_h_0()
            .bg(rgb(0xffffff))
            .border_r_1()
            .border_color(rgb(LINE))
            .child(header)
            .child(
                div()
                    .id(("edit-panel", state.tab as usize))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_3()
                    .child(if state.tab == Tab::Custom {
                        draft.type_controls(self.busy, cx)
                    } else {
                        draft.style_controls(self.busy, cx)
                    }),
            )
            .child(footer)
    }
}
