//! Reusable named settings for the import and detailed-search dialogs.

use std::path::Path;

use crate::ui::theme::rgb;
use gpui::{App, Context, Div, Entity, Window, div, prelude::*, px};
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};

use crate::services::operations::presets::{Collection, Edit, Snapshot};
use crate::ui::label;

pub(crate) trait Owner: Sized + 'static {
    type Value: Clone + Eq + 'static;
    const COLLECTION: Collection<Self::Value>;
    const TITLE: &'static str;
    fn presets(&mut self) -> &mut Presets<Self::Value>;
    fn current(&self, cx: &App) -> Result<Self::Value, &'static str>;
    fn restore(
        &mut self,
        value: Self::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str>;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Task {
    New,
    Rename,
    Update,
    Delete,
}

impl Task {
    fn label(self) -> &'static str {
        match self {
            Self::New => "preset-create",
            Self::Rename => "preset-rename",
            Self::Update => "preset-update",
            Self::Delete => "preset-delete",
        }
    }

    fn uses_name(self) -> bool {
        matches!(self, Self::New | Self::Rename)
    }
}

pub(crate) struct Presets<T> {
    snapshot: Option<Snapshot<T>>,
    selected: Option<String>,
    operation: Option<Task>,
    input: Entity<InputState>,
    message: Option<&'static str>,
}

impl<T: Clone + Eq + 'static> Presets<T> {
    pub(crate) fn new<O: Owner<Value = T>>(
        db: &Path,
        window: &mut Window,
        cx: &mut Context<O>,
    ) -> Self {
        Self {
            snapshot: O::COLLECTION.load(db).ok(),
            selected: None,
            operation: None,
            input: cx.new(|cx| InputState::new(window, cx).placeholder(label("preset-new"))),
            message: None,
        }
    }

    /// A selection is actionable only after any named edit has finished.
    pub(crate) fn selection(&self) -> Option<(&str, &Snapshot<T>)> {
        if self.operation.is_some() {
            return None;
        }
        let name = self.selected.as_deref()?;
        Some((name, self.snapshot.as_ref()?))
    }

    pub(crate) fn composing(&self, cx: &App) -> bool {
        self.operation.is_some_and(Task::uses_name) && self.input.read(cx).is_composing()
    }

    /// Cancel the inline editor without discarding its parent preview.
    pub(crate) fn cancel(&mut self) -> bool {
        if self.operation.take().is_none() {
            return false;
        }
        self.message = None;
        true
    }

    fn start(&mut self, task: Task, window: &mut Window, cx: &mut App) {
        self.message = None;
        self.operation = Some(task);
        if task.uses_name() {
            let current = if task == Task::Rename {
                self.selected.clone().unwrap_or_default()
            } else {
                String::new()
            };
            self.input.update(cx, |input, cx| {
                input.set_value(current, window, cx);
                input.focus(window, cx);
            });
        }
    }

    fn commit<O: Owner<Value = T>>(
        owner: &mut O,
        task: Task,
        cx: &App,
    ) -> Result<(), &'static str> {
        let name = owner.presets().input.read(cx).value();
        let selected = owner.presets().selected.clone().unwrap_or_default();
        let edit = match task {
            Task::New => Edit::New(&name, owner.current(cx)?),
            Task::Update => Edit::Update(&selected, owner.current(cx)?),
            Task::Rename => Edit::Rename(&selected, &name),
            Task::Delete => Edit::Delete(&selected),
        };
        let state = owner.presets();
        state.selected = state
            .snapshot
            .as_mut()
            .ok_or("preset-unavailable")?
            .edit(edit)?;
        state.operation = None;
        state.message = Some(if task == Task::Delete {
            "preset-deleted"
        } else {
            "preset-saved"
        });
        Ok(())
    }

    fn edit<O: Owner<Value = T>>(&self, task: Task, disabled: bool, cx: &Context<O>) -> Div {
        let confirm = match task {
            Task::New => "preset-save",
            Task::Rename => "preset-rename",
            Task::Update => "preset-update-confirm",
            Task::Delete => "preset-delete-confirm",
        };
        h_flex()
            .gap_2()
            .child(label(task.label()))
            .child(if task.uses_name() {
                div().flex_1().min_w_0().child(
                    Input::new(&self.input)
                        .small()
                        .aria_label(label("preset-new"))
                        .disabled(disabled),
                )
            } else {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(self.selected.clone().unwrap_or_default())
            })
            .child(
                Button::new("preset-confirm")
                    .small()
                    .primary()
                    .label(label(confirm))
                    .disabled(disabled || self.composing(cx))
                    .on_click(cx.listener(move |this: &mut O, _, _, cx| {
                        if this.presets().composing(cx) {
                            return;
                        }
                        if let Err(message) = Self::commit(this, task, cx) {
                            this.presets().message = Some(message);
                        }
                        cx.notify();
                    })),
            )
            .child(
                Button::new("preset-cancel")
                    .small()
                    .ghost()
                    .label(label("cancel"))
                    .on_click(cx.listener(|this: &mut O, _, _, cx| {
                        this.presets().cancel();
                        cx.notify();
                    })),
            )
    }

    fn picker<O: Owner<Value = T>>(&self, disabled: bool, cx: &Context<O>) -> Div {
        let selected = self.selected.clone();
        let view = cx.entity();
        let Some(snapshot) = &self.snapshot else {
            return div();
        };
        let names = snapshot.entries().keys().cloned().collect::<Vec<_>>();
        let empty = names.is_empty();
        let menu = Button::new("preset-picker")
            .small()
            .outline()
            .label(label(O::TITLE))
            .disabled(disabled || empty)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.min_w(px(192.)).max_h(px(240.)).scrollable(true);
                for name in &names {
                    let view = view.clone();
                    let name = name.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name.clone())
                            .checked(selected.as_ref() == Some(&name))
                            .on_click(move |_, window, cx| {
                                view.update(cx, |this, cx| {
                                    if let Some(value) = this
                                        .presets()
                                        .snapshot
                                        .as_ref()
                                        .and_then(|state| state.entries().get(&name))
                                        .cloned()
                                    {
                                        match this.restore(value, window, cx) {
                                            Ok(()) => {
                                                this.presets().selected = Some(name.clone());
                                                this.presets().message = None;
                                            }
                                            Err(message) => this.presets().message = Some(message),
                                        }
                                        cx.notify();
                                    }
                                });
                            }),
                    );
                }
                menu
            });
        let current = self.selected.clone().unwrap_or_else(|| {
            label(if empty {
                "preset-empty"
            } else {
                "preset-select"
            })
            .to_owned()
        });
        h_flex()
            .gap_1()
            .child(menu)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .child(current),
            )
            .children(
                [Task::New, Task::Update, Task::Rename, Task::Delete].map(|task| {
                    Button::new(task.label())
                        .small()
                        .outline()
                        .label(label(task.label()))
                        .disabled(disabled || (task != Task::New && self.selected.is_none()))
                        .on_click(cx.listener(move |this: &mut O, _, window, cx| {
                            this.presets().start(task, window, cx);
                            cx.notify();
                        }))
                }),
            )
    }

    pub(crate) fn render<O: Owner<Value = T>>(&self, disabled: bool, cx: &Context<O>) -> Div {
        if self.snapshot.is_none() {
            return div()
                .text_color(rgb(crate::ui::theme::ERROR))
                .child(label("preset-unavailable"));
        }
        v_flex()
            .gap_1()
            .flex_shrink_0()
            .child(match self.operation {
                Some(task) => self.edit(task, disabled, cx),
                None => self.picker(disabled, cx),
            })
            .when_some(self.message, |panel, message| {
                let ok = matches!(message, "preset-saved" | "preset-deleted");
                panel.child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(if ok {
                            crate::ui::theme::ACCENT
                        } else {
                            crate::ui::theme::ERROR
                        }))
                        .child(label(message)),
                )
            })
    }
}
