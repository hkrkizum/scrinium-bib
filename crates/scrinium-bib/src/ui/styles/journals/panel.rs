//! The local draft stays isolated until Save. Switching rows must neither
//! drop pending edits nor transfer the previous input's undo history.
mod transfer;

use crate::ui::theme::rgb;
use gpui::{App, Context, Div, Entity, WeakEntity, Window, div, prelude::*, px, uniform_list};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use std::ops::Range;

use super::{
    Manager,
    data::{Dictionary, Entry, Variant},
    label, storage,
};
use crate::ui::theme::ACCENT;

const KEYS: [&str; 6] = ["full", "serials", "aliases", "nlm", "iso", "custom"];

pub(super) struct Panel {
    owner: WeakEntity<Manager>,
    saved: Dictionary,
    draft: Dictionary,
    seed: Option<Entry>,
    sample: bool,
    selected: Option<usize>,
    fields: [Entity<InputState>; 6],
    search: Entity<InputState>,
    path: Entity<InputState>,
    feedback: Option<(String, bool)>,
    pub(super) busy: bool,
}

fn input(
    value: &str,
    hint: &'static str,
    window: &mut Window,
    cx: &mut Context<Panel>,
) -> Entity<InputState> {
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .default_value(value.to_owned())
            .placeholder(hint)
    });
    cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            this.feedback = None;
            cx.notify();
        }
    })
    .detach();
    input
}

fn note(key: &'static str) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(0x566976))
        .child(label(key))
}

fn button(key: &'static str) -> Button {
    Button::new(key).small().outline().label(label(key))
}

impl Panel {
    pub(super) fn new(
        owner: WeakEntity<Manager>,
        saved: Dictionary,
        seed: Option<Entry>,
        sample: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            owner,
            draft: saved.clone(),
            saved,
            seed,
            sample,
            selected: None,
            fields: std::array::from_fn(|_| input("", "", window, cx)),
            search: input("", label("find"), window, cx),
            path: cx.new(|cx| InputState::new(window, cx).placeholder(label("path"))),
            feedback: None,
            busy: false,
        }
    }

    fn value(&self, cx: &App) -> Entry {
        Entry::from_columns(std::array::from_fn(|i| {
            self.fields[i].read(cx).value().trim().to_owned()
        }))
    }

    fn dirty(&self, cx: &App) -> bool {
        let row = self.selected.and_then(|i| self.draft.entries.get(i));
        self.value(cx) != row.cloned().unwrap_or_default()
    }

    fn composing(&self, cx: &App) -> bool {
        self.fields
            .iter()
            .chain([&self.search, &self.path])
            .any(|input| input.read(cx).is_composing())
    }

    fn edit(
        &mut self,
        index: Option<usize>,
        seed: Option<Entry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = index;
        let entry = seed
            .or_else(|| index.and_then(|i| self.draft.entries.get(i).cloned()))
            .unwrap_or_default();
        self.fields = entry.columns().map(|value| input(value, "", window, cx));
        self.feedback = None;
        cx.notify();
    }

    fn store_row(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.dirty(cx) {
            return true;
        }
        let index = self.selected.unwrap_or(self.draft.entries.len());
        match self.draft.put(self.selected, self.value(cx)) {
            Ok(()) => {
                self.selected = Some(index);
                self.feedback = None;
                cx.notify();
                true
            }
            Err(key) => {
                self.feedback = Some((label(key).into(), true));
                cx.notify();
                false
            }
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.composing(cx) || !self.store_row(cx) {
            return;
        }
        let before = self.saved.clone();
        let next = self.draft.clone();
        self.busy = true;
        cx.notify();
        let task =
            cx.background_spawn(async move { storage::save(&storage::path(), &before, &next) });
        cx.spawn_in(window, async move |panel, cx| {
            let result = task.await;
            // An accepted save may finish after its preview is closed.
            let _ = panel.update_in(cx, |this, window, cx| {
                this.busy = false;
                if let Err(key) = result {
                    this.feedback = Some((label(key).into(), true));
                    cx.notify();
                    return;
                }
                window.close_dialog(cx);
                // A closed parent has no pending preview to refresh.
                let _ = this.owner.update(cx, |manager, cx| {
                    manager.status = label("saved").into();
                    manager.refresh_after_save(cx);
                });
            });
        })
        .detach();
    }

    fn mode(&self, cx: &Context<Self>) -> Div {
        let preferred = self.draft.variant;
        let choices = [
            ("stored", Variant::Stored),
            ("nlm", Variant::Nlm),
            ("iso", Variant::Iso),
            ("custom", Variant::Custom),
        ];
        v_flex()
            .gap_1()
            .w_full()
            .child(
                h_flex()
                    .gap_2()
                    .child(label("variant"))
                    .children(choices.map(|(name, mode)| {
                        button(name)
                            .when(mode == preferred, |b| b.primary())
                            .aria_selected(mode == preferred)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.draft.variant = mode;
                                this.feedback = None;
                                cx.notify();
                            }))
                    }))
                    .child(div().flex_1().min_w_0().child(note("scope"))),
            )
            .child(note(if preferred == Variant::Stored {
                "stored-help"
            } else {
                "preferred-help"
            }))
    }

    fn list(&self, locked: bool, cx: &Context<Self>) -> Div {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let visible = self
            .draft
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.matches(&query))
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let count = visible.len();
        v_flex()
            .w(px(245.))
            .h_full()
            .gap_2()
            .pr_2()
            .border_r_1()
            .border_color(rgb(0xdce3e8))
            .child(
                Input::new(&self.search)
                    .small()
                    .aria_label(label("find"))
                    .cleanable(true),
            )
            .child(
                h_flex()
                    .justify_between()
                    .child(format!("{} {}", count, label("rows")))
                    .child(
                        button("new")
                            .disabled(locked)
                            .on_click(cx.listener(|this, _, w, cx| this.edit(None, None, w, cx))),
                    ),
            )
            .when(count == 0, |column| column.child(note("empty")))
            .child(
                uniform_list(
                    ("journal-rows", count),
                    count,
                    cx.processor(move |this, range: Range<usize>, _, cx| {
                        range
                            .filter_map(|index| {
                                let i = *visible.get(index)?;
                                let entry = this.draft.entries.get(i)?;
                                Some(
                                    v_flex()
                                        .id(("journal-row", i))
                                        .h(px(48.))
                                        .px_2()
                                        .justify_center()
                                        .rounded_md()
                                        .when(this.selected == Some(i), |row| {
                                            row.bg(rgb(crate::ui::theme::TINT))
                                        })
                                        .child(div().truncate().child(entry.title.clone()))
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(rgb(0x566976))
                                                .truncate()
                                                .child(if entry.issn.is_empty() {
                                                    entry.nlm.clone()
                                                } else {
                                                    entry.issn.clone()
                                                }),
                                        )
                                        .when(!locked, |row| {
                                            row.cursor_pointer()
                                                .hover(|row| row.bg(rgb(0xf0f5f7)))
                                                .on_click(cx.listener(move |this, _, w, cx| {
                                                    this.edit(Some(i), None, w, cx)
                                                }))
                                        }),
                                )
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .flex_1()
                .min_h_0()
                .w_full(),
            )
    }

    fn fields(&self, dirty: bool, ime: bool, cx: &Context<Self>) -> Div {
        let add = if self.selected.is_some() {
            "update"
        } else {
            "add"
        };
        let seed = if self.sample { "sample" } else { "seed" };
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .children(KEYS.into_iter().zip(&self.fields).map(|(key, input)| {
                h_flex()
                    .gap_2()
                    .child(div().w(px(78.)).child(label(key)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(input).small().aria_label(label(key))),
                    )
            }))
            .child(note("separator"))
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        button(seed)
                            .disabled(ime || dirty || self.seed.is_none())
                            .on_click(cx.listener(|this, _, w, cx| {
                                if let Some(seed) = this.seed.clone() {
                                    let (index, row) = this.draft.teach(seed);
                                    this.edit(index, Some(row), w, cx);
                                }
                            })),
                    )
                    .child(
                        button("delete")
                            .disabled(ime || dirty || self.selected.is_none())
                            .on_click(cx.listener(|this, _, w, cx| {
                                if let Some(i) =
                                    this.selected.filter(|&i| i < this.draft.entries.len())
                                {
                                    this.draft.entries.remove(i);
                                    this.edit(None, None, w, cx);
                                }
                            })),
                    )
                    .child(div().flex_1())
                    .child(button("undo").disabled(ime || !dirty).on_click(
                        cx.listener(|this, _, w, cx| this.edit(this.selected, None, w, cx)),
                    ))
                    .child(button(add).disabled(ime || !dirty).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.store_row(cx);
                        },
                    ))),
            )
    }

    fn footer(&self, ime: bool, dirty: bool, cx: &Context<Self>) -> Div {
        let (text, error) = self.feedback.clone().unwrap_or_else(|| {
            let text = if self.busy {
                label("busy")
            } else if dirty {
                label("dirty")
            } else if self.saved != self.draft {
                label("staged")
            } else {
                ""
            };
            (text.to_owned(), false)
        });
        h_flex()
            .gap_2()
            .w_full()
            .pt_2()
            .border_t_1()
            .border_color(rgb(0xdce3e8))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.))
                    .text_color(rgb(if error {
                        crate::ui::theme::ERROR
                    } else {
                        ACCENT
                    }))
                    .child(text),
            )
            .child(
                button("save")
                    .primary()
                    .disabled(self.busy || ime)
                    .on_click(cx.listener(|this, _, w, cx| this.save(w, cx))),
            )
            .child(
                button("cancel")
                    .disabled(self.busy)
                    .on_click(|_, w, cx| w.close_dialog(cx)),
            )
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ime = self.composing(cx);
        let dirty = self.dirty(cx);
        let body = if self.busy {
            v_flex()
                .items_center()
                .justify_center()
                .child(label("busy"))
        } else {
            v_flex()
                .w_full()
                .gap_2()
                .child(self.mode(cx))
                .child(
                    h_flex()
                        .w_full()
                        .h(px(272.))
                        .gap_3()
                        .items_start()
                        .child(self.list(ime || dirty, cx))
                        .child(self.fields(dirty, ime, cx)),
                )
                .child(self.files(ime || dirty, cx))
        };
        v_flex()
            .gap_2()
            .w_full()
            .text_size(px(14.))
            .text_color(rgb(0x1c303f))
            .child(body.h(px(418.)).flex_none())
            .child(self.footer(ime, dirty, cx))
    }
}
