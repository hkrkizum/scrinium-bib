//! Reusable named settings for the import and detailed-search dialogs.

#[path = "changes.rs"]
mod changes;

use std::{collections::BTreeMap, io, path::Path};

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

use self::changes::{Edit, change};
use crate::ui::{
    config::{self, LibraryConfig},
    label,
};

type Entries<T> = BTreeMap<String, T>;
pub(crate) type IdentityMap = fn(&mut LibraryConfig) -> &mut Entries<String>;

fn persist<T: Eq + Clone>(
    db: &Path,
    shown: &mut Entries<T>,
    entries: fn(&mut LibraryConfig) -> &mut Entries<T>,
    mut identities: Option<(IdentityMap, &mut Entries<String>)>,
    edit: Edit<'_, T>,
) -> Result<Option<String>, &'static str> {
    let mut failure = "preset-write-error";
    let mut selected = None;
    let mut updated = Entries::new();
    let mut updated_ids = Entries::new();
    config::update_library(db, |settings| {
        let old = match &edit {
            Edit::New(..) => None,
            Edit::Rename(name, _) | Edit::Delete(name) | Edit::Update(name, _) => Some(*name),
        };
        let values = entries(settings);
        selected = change(values, shown, edit).map_err(|message| {
            failure = message;
            io::Error::other(message)
        })?;
        updated = values.clone();
        if let Some((map, shown_ids)) = &mut identities {
            let ids = map(settings);
            if let Some(name) = old
                && ids.get(name) != shown_ids.get(name)
            {
                failure = "preset-stale";
                return Err(io::Error::other(failure));
            }
            let previous = old.and_then(|name| ids.remove(name));
            if let Some(name) = &selected {
                let id = match previous {
                    Some(id) => id,
                    None => crate::ui::papers::new_identity()?,
                };
                ids.insert(name.clone(), id);
            }
            updated_ids = ids.clone();
        }
        Ok(())
    })
    .map_err(|_| failure)?;
    // Publish both fields together, only after the new settings are durable.
    if let Some((_, shown_ids)) = identities {
        *shown_ids = updated_ids;
    }
    *shown = updated;
    Ok(selected)
}

pub(crate) trait Owner: Sized + 'static {
    type Value: Clone + Eq + 'static;
    const IDENTITIES: Option<IdentityMap> = None;
    const TITLE: &'static str;
    fn entries(settings: &mut LibraryConfig) -> &mut Entries<Self::Value>;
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
    db: std::path::PathBuf,
    shown: Entries<T>,
    identities: Entries<String>,
    selected: Option<String>,
    operation: Option<Task>,
    input: Entity<InputState>,
    message: Option<&'static str>,
    unavailable: bool,
}

impl<T: Clone + Eq + 'static> Presets<T> {
    pub(crate) fn new<O: Owner<Value = T>>(
        db: &Path,
        window: &mut Window,
        cx: &mut Context<O>,
    ) -> Self {
        let entries = config::library(db).map(|mut cfg| {
            let shown = std::mem::take(O::entries(&mut cfg));
            let identities = O::IDENTITIES
                .map(|ids| std::mem::take(ids(&mut cfg)))
                .unwrap_or_default();
            (shown, identities)
        });
        let unavailable = entries.is_err();
        let (shown, identities) = entries.unwrap_or_default();
        Self {
            db: db.to_owned(),
            unavailable,
            shown,
            identities,
            selected: None,
            operation: None,
            input: cx.new(|cx| InputState::new(window, cx).placeholder(label("preset-new"))),
            message: None,
        }
    }

    /// A selection is actionable only after any named edit has finished.
    pub(crate) fn selected_entry(&self) -> Option<(&str, &T)> {
        if self.operation.is_some() {
            return None;
        }
        let name = self.selected.as_deref()?;
        Some((name, self.shown.get(name)?))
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
        state.selected = persist(
            &state.db,
            &mut state.shown,
            O::entries,
            O::IDENTITIES.map(|map| (map, &mut state.identities)),
            edit,
        )?;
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
        let names = self.shown.keys().cloned().collect::<Vec<_>>();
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
                                    if let Some(value) = this.presets().shown.get(&name).cloned() {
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
        if self.unavailable {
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

#[cfg(test)]
mod tests {
    use super::changes::Edit::*;
    use super::*;

    #[test]
    fn edits_persist_per_library_and_reload_unrelated_settings_before_write()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let db = folder.path().join("source.sqlite3");
        let other = folder.path().join("other.sqlite3");
        let mut shown = Entries::new();
        let searches: fn(&mut LibraryConfig) -> &mut Entries<String> =
            |config| &mut config.searches;
        persist(
            &db,
            &mut shown,
            searches,
            None,
            New("One", "year:2010".to_owned()),
        )?;
        let mut stale = shown.clone();
        config::update_library(&db, |config| {
            config.copy_format = "at".into();
            Ok(())
        })?;
        persist(
            &db,
            &mut shown,
            searches,
            None,
            Update("One", "year:2024".to_owned()),
        )?;
        assert_eq!(
            persist(&db, &mut stale, searches, None, Delete("One")),
            Err("preset-stale")
        );
        assert_eq!(stale["One"], "year:2010");
        persist(&db, &mut shown, searches, None, Rename("One", "Two"))?;
        let reloaded = config::library(&db)?;
        assert_eq!(reloaded.searches["Two"], "year:2024");
        assert_eq!(reloaded.copy_format, "at");
        assert!(config::library(&other)?.searches.is_empty());
        persist(&db, &mut shown, searches, None, Delete("Two"))?;
        assert!(config::library(&db)?.searches.is_empty());
        Ok(())
    }
}

#[cfg(test)]
mod identity_tests {
    use super::changes::Edit::*;
    use super::*;

    #[test]
    fn rename_and_update_keep_identity_but_stale_edits_cannot_target_recreated_values()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite3");
        let mut shown = Entries::new();
        let mut ids = Entries::new();
        let searches: fn(&mut LibraryConfig) -> &mut Entries<String> = |cfg| &mut cfg.searches;
        let identities: IdentityMap = |cfg| &mut cfg.search_ids;
        persist(
            &path,
            &mut shown,
            searches,
            Some((identities, &mut ids)),
            New("A", "year:2022".into()),
        )?;
        let original = ids["A"].clone();
        persist(
            &path,
            &mut shown,
            searches,
            Some((identities, &mut ids)),
            Rename("A", "B"),
        )?;
        persist(
            &path,
            &mut shown,
            searches,
            Some((identities, &mut ids)),
            Update("B", "year:2021".into()),
        )?;
        assert_eq!(ids["B"], original);
        let mut stale = ids.clone();
        persist(
            &path,
            &mut shown,
            searches,
            Some((identities, &mut ids)),
            Delete("B"),
        )?;
        assert!(ids.is_empty());
        persist(
            &path,
            &mut shown,
            searches,
            Some((identities, &mut ids)),
            New("B", "year:2021".into()),
        )?;
        assert_ne!(ids["B"], original);
        assert_eq!(
            persist(
                &path,
                &mut shown,
                searches,
                Some((identities, &mut stale)),
                Delete("B")
            ),
            Err("preset-stale")
        );
        assert_eq!(config::library(&path)?.search_ids, ids);
        Ok(())
    }
}
