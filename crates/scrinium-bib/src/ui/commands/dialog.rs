//! Search and edit the same actions that key events dispatch.
use super::{Action, Issue, Keymap, host::stroke, search::CommandSearch as _};
use crate::ui::{
    LibraryView, config, label,
    theme::{ACCENT, ERROR, HOVER, INK, LINE, MUTED, TINT, rgb},
};
use gpui::{
    Context, Div, Entity, FontWeight, KeyDownEvent, ScrollStrategy, UniformListScrollHandle,
    WeakEntity, Window, div, prelude::*, px, uniform_list,
};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    scroll::Scrollbar,
    v_flex,
};
use std::{cell::Cell, ops::Range};

struct Picker {
    owner: WeakEntity<LibraryView>,
    keys: Keymap,
    query: Entity<InputState>,
    recorder: gpui::FocusHandle,
    edit: bool,
    rows: Vec<Action>,
    index: usize,
    scroll: UniformListScrollHandle,
    recording: Option<Action>,
    draft: String,
    changed: bool,
    error: Option<String>,
}

pub(super) fn open(
    view: &LibraryView,
    edit: bool,
    window: &mut Window,
    cx: &mut Context<LibraryView>,
) {
    let owner = cx.weak_entity();
    let keys = view.shortcuts.keys.clone();
    let query = cx.new(|cx| InputState::new(window, cx).placeholder(label("cmd-filter")));
    let panel = cx.new(|cx| {
        cx.subscribe_in(
            &query,
            window,
            |this: &mut Picker, field, event: &InputEvent, _, cx| {
                if this.recording.is_none() && matches!(event, InputEvent::Change) {
                    this.rows = this.keys.filter(&field.read(cx).value());
                    this.select(0, cx);
                }
            },
        )
        .detach();
        Picker {
            owner,
            rows: keys.filter(""),
            keys,
            query,
            recorder: cx.focus_handle(),
            edit,
            index: 0,
            scroll: UniformListScrollHandle::new(),
            recording: None,
            draft: String::new(),
            changed: false,
            error: None,
        }
    });
    let first = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            panel
                .read(cx)
                .query
                .clone()
                .update(cx, |input, cx| input.focus(window, cx));
        }
        dialog
            .title(label(if edit { "cmd-bindings" } else { "cmd-palette" }))
            .centered()
            .w(px(650.))
            .overlay_closable(false)
            .keyboard(false)
            .child(panel.clone())
    });
}

impl Picker {
    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.index = index.min(self.rows.len().saturating_sub(1));
        if !self.rows.is_empty() {
            self.scroll
                .scroll_to_item(self.index, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn enabled(&self, action: Action, window: &Window, cx: &Context<Self>) -> bool {
        self.edit
            || self
                .owner
                .upgrade()
                .is_some_and(|o| o.read(cx).command_enabled(action, window))
    }

    fn choose(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if !self.enabled(action, window, cx) || self.recording.is_some() {
            return;
        }
        if self.edit {
            self.recording = Some(action);
            self.draft.clear();
            self.changed = false;
            self.error = None;
            self.recorder.focus(window, cx);
            cx.notify();
        } else {
            window.close_dialog(cx);
            if action != Action::Palette {
                let owner = self.owner.clone();
                window.defer(cx, move |window, cx| {
                    let _ = owner.update(cx, |view, cx| view.execute(action, window, cx));
                });
            }
        }
    }

    fn end_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recording = None;
        self.error = None;
        self.query.update(cx, |input, cx| input.focus(window, cx));
        self.rows = self.keys.filter(&self.query.read(cx).value());
        self.select(self.index, cx);
    }

    fn change(&mut self, keys: String, cx: &mut Context<Self>) {
        if let Some(action) = self.recording {
            self.error = self
                .keys
                .check(action, &keys)
                .err()
                .map(|issue| match issue {
                    Issue::NeedsSecondKey => label("cmd-next").into(),
                    Issue::Invalid => label("cmd-invalid").into(),
                    Issue::Conflict(other) => {
                        format!("{}  {}", label("cmd-conflict"), label(other.text()))
                    }
                });
            self.changed = true;
            self.draft = keys;
            cx.notify();
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(action) = self.recording else { return };
        let mut keys = self.keys.clone();
        if !self.changed
            || self.draft == self.keys.get(action)
            || self.error.is_some()
            || keys.assign(action, &self.draft).is_err()
        {
            return;
        }
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        if let Err(error) = config::shortcuts::save(&self.keys, &keys) {
            self.error = Some(
                label(if error.kind() == std::io::ErrorKind::AlreadyExists {
                    "cmd-stale"
                } else {
                    "cmd-write-failed"
                })
                .into(),
            );
            cx.notify();
            return;
        }
        self.keys = keys.clone();
        owner.update(cx, |view, cx| {
            view.shortcuts.keys = keys;
            cx.notify();
        });
        self.end_recording(window, cx);
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.is_modifier_key() || self.query.read(cx).is_composing() {
            return;
        }
        let plain = !key.modifiers.modified();
        if self.recording.is_some() {
            if !event.is_held {
                match key.key.as_str() {
                    "escape" if plain => self.end_recording(window, cx),
                    "enter" if plain => self.save(window, cx),
                    "backspace" | "delete" if plain => self.change(String::new(), cx),
                    _ => {
                        let next = stroke(key);
                        if next.is_empty() {
                            self.error = Some(label("cmd-invalid").into());
                            cx.notify();
                        } else if self.draft.is_empty()
                            || self.draft.contains(' ')
                            || self.error.as_ref().is_some_and(|_| {
                                !crate::policy::keymap::valid_stroke(&self.draft, false)
                            })
                        {
                            self.change(next, cx);
                        } else {
                            self.change(format!("{} {next}", self.draft), cx);
                        }
                    }
                }
            }
        } else if plain {
            match key.key.as_str() {
                "escape" => window.close_dialog(cx),
                "enter" => {
                    if let Some(&action) = self.rows.get(self.index)
                        && !event.is_held
                    {
                        self.choose(action, window, cx);
                    }
                }
                "up" => self.select(self.index.checked_sub(1).unwrap_or(self.rows.len()), cx),
                "down" => self.select((self.index + 1) % self.rows.len().max(1), cx),
                _ => return,
            }
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn row(
        &self,
        index: usize,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let &action = self.rows.get(index)?;
        let active = self.index == index;
        let enabled = self.enabled(action, window, cx);
        let key = self.keys.get(action);
        Some(
            h_flex()
                .id(("command", index))
                .w_full()
                .h(px(36.))
                .gap_2()
                .px_3()
                .rounded_md()
                .when(active, |row| row.bg(rgb(TINT)))
                .text_color(rgb(if !enabled {
                    MUTED
                } else if active {
                    ACCENT
                } else {
                    INK
                }))
                .when(enabled, |row| {
                    row.cursor_pointer()
                        .hover(|s| s.bg(rgb(HOVER)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.index = index;
                            this.choose(action, window, cx);
                        }))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(label(action.text())),
                )
                .when(!enabled, |row| {
                    row.child(div().text_xs().child(label("cmd-disabled")))
                })
                .when(self.edit && action.list_only(), |row| {
                    row.child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(label("shortcuts-list")),
                    )
                })
                .when(!key.is_empty(), |row| {
                    row.child(
                        div()
                            .text_size(px(12.))
                            .border_1()
                            .border_color(rgb(LINE))
                            .rounded_md()
                            .px_2()
                            .py_0p5()
                            .child(key.to_owned()),
                    )
                }),
        )
    }

    fn controls(&self, action: Action, cx: &Context<Self>) -> Div {
        let current = self.keys.get(action);
        let show = |s: &str| {
            if s.is_empty() {
                label("cmd-unbound").to_owned()
            } else {
                s.to_owned()
            }
        };
        v_flex()
            .gap_3()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label(action.text())),
            )
            .child(format!("{}  {}", label("cmd-current"), show(current)))
            .child(
                div()
                    .bg(rgb(TINT))
                    .text_color(rgb(ACCENT))
                    .p_3()
                    .rounded_md()
                    .child(if self.changed {
                        show(&self.draft)
                    } else {
                        label("cmd-listening").into()
                    }),
            )
            .child(
                div()
                    .text_color(rgb(
                        if self.keys.check(action, &self.draft) == Err(Issue::NeedsSecondKey) {
                            ACCENT
                        } else if self.error.is_some() {
                            ERROR
                        } else {
                            MUTED
                        },
                    ))
                    .child(
                        self.error
                            .clone()
                            .unwrap_or_else(|| label("cmd-record").into()),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("apply-keys")
                            .small()
                            .primary()
                            .label(label("cmd-apply"))
                            .disabled(
                                !self.changed || self.error.is_some() || self.draft == current,
                            )
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    )
                    .child(
                        Button::new("cancel-keys")
                            .small()
                            .label(label("cancel"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.end_recording(window, cx)),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("clear-keys")
                            .small()
                            .ghost()
                            .label(label("cmd-clear"))
                            .on_click(cx.listener(|this, _, _, cx| this.change(String::new(), cx))),
                    )
                    .child(
                        Button::new("reset-keys")
                            .small()
                            .ghost()
                            .label(label("cmd-reset"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change(action.default_key().to_owned(), cx)
                            })),
                    ),
            )
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex()
            .gap_3()
            .text_sm()
            .text_color(rgb(INK))
            .capture_key_down(cx.listener(Self::key));
        if let Some(action) = self.recording {
            // Native input editing actions must not consume the recorded keys.
            return body
                .track_focus(&self.recorder)
                .child(self.controls(action, cx));
        }
        body = body.child(Input::new(&self.query).aria_label(label("cmd-filter")));
        if self.rows.is_empty() {
            body = body.child(div().p_4().text_color(rgb(MUTED)).child(label("cmd-empty")));
        } else {
            let height = (window.viewport_size().height - px(235.)).clamp(px(108.), px(324.));
            body = body.child(
                div()
                    .relative()
                    .h(height)
                    .w_full()
                    .child(
                        uniform_list(
                            "commands",
                            self.rows.len(),
                            cx.processor(|this, range: Range<usize>, window, cx| {
                                range
                                    .filter_map(|i| this.row(i, window, cx))
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&self.scroll)
                        .size_full(),
                    )
                    .child(Scrollbar::vertical(&self.scroll).viewport_from_layout()),
            );
        }
        body.child(
            div()
                .text_color(rgb(MUTED))
                .text_size(px(12.))
                .child(label(if self.edit {
                    "cmd-edit-hint"
                } else {
                    "cmd-palette-hint"
                })),
        )
    }
}
