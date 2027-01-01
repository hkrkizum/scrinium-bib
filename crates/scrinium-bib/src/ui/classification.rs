//! Library navigation and bulk actions, independent of the bibliography draft.
use gpui::{Context, Entity, Window, prelude::*};
use gpui_kit::component::input::InputState;
use reference_domain::{Label, LabelId, LabelKind};

use crate::ui::{
    LibraryView, label,
    selection::Selection,
    worker::{Command, Failure, Scope},
};
use crate::widgets::disclosure::Disclosure;

/// An unfinished create or rename action.
pub(super) struct LabelForm {
    pub kind: LabelKind,
    pub original: Option<Label>,
    pub input: Entity<InputState>,
}

/// The latest catalog and the controls for updating it.
#[derive(Default)]
pub(super) struct Classification {
    pub collections: Disclosure,
    pub tags: Disclosure,
    pub labels: Vec<Label>,
    pub selection: Selection,
    pub form: Option<LabelForm>,
    /// Success message for the one outstanding sidebar action.
    pub pending: Option<&'static str>,
    pub feedback: Option<Result<&'static str, &'static str>>,
}

impl Classification {
    /// The session's section state is independent of the current scope and selection.
    pub(super) fn group_mut(&mut self, kind: LabelKind) -> &mut Disclosure {
        match kind {
            LabelKind::Collection => &mut self.collections,
            LabelKind::Tag => &mut self.tags,
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn renaming(&self) -> bool {
        self.form
            .as_ref()
            .is_some_and(|form| form.original.is_some())
    }
}

impl LibraryView {
    pub(super) fn switch_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if self.classification.busy() || (scope == Scope::Trash && self.editor.saving) {
            return;
        }
        if scope == Scope::Trash && self.classification.form.is_some() {
            self.classification.feedback = Some(Err("finish-label"));
            cx.notify();
            return;
        }
        if self.query.in_trash() != (scope == Scope::Trash) {
            self.classification.selection.clear();
            self.selected = None;
        }
        self.query.scope = scope;
        if self.classification.form.is_none() {
            self.layout.show_list();
            self.classification.feedback = None;
        }
        self.load(0, cx);
    }

    pub(super) fn open_label_form(
        &mut self,
        kind: LabelKind,
        original: Option<Label>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.query.in_trash()
            || self.classification.busy()
            || self.classification.form.is_some()
            || self.unavailable
        {
            return;
        }
        let hint = match kind {
            LabelKind::Tag => "tag-name",
            LabelKind::Collection => "collection-name",
        };
        let name = original
            .as_ref()
            .map(|item| item.name.clone())
            .unwrap_or_default();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(label(hint))
                .default_value(name)
        });
        input.update(cx, |state, cx| state.focus(window, cx));
        self.classification.group_mut(kind).open();
        self.classification.form = Some(LabelForm {
            kind,
            original,
            input,
        });
        self.classification.feedback = None;
        cx.notify();
    }

    pub(super) fn save_label(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.classification.form else {
            return;
        };
        let input = form.input.read(cx);
        if input.is_composing() {
            return;
        }
        let name = input.value().to_string();
        let command = match &form.original {
            Some(original) => Command::RenameLabel {
                original: original.clone(),
                name,
            },
            None => Command::CreateLabel {
                kind: form.kind,
                name,
            },
        };
        let message = if form.original.is_some() {
            "renamed"
        } else {
            "created"
        };
        self.send_action(command, message, cx);
    }

    pub(super) fn change_links(&mut self, label: LabelId, assigned: bool, cx: &mut Context<Self>) {
        if self.query.in_trash()
            || self.results.current().is_none()
            || self.classification.form.is_some()
        {
            return;
        }
        let ids = self.classification.selection.targets(label, assigned);
        if !ids.is_empty() {
            self.send_action(
                Command::SetMembership {
                    label,
                    ids,
                    assigned,
                },
                "membership-saved",
                cx,
            );
        }
    }

    pub(super) fn editing_checked(&self) -> bool {
        self.editing.as_ref().is_some_and(|edit| {
            self.classification
                .selection
                .checked
                .contains(&edit.original.id)
        })
    }

    pub(super) fn move_checked(&mut self, cx: &mut Context<Self>) {
        let selection = &self.classification.selection;
        if self.query.in_trash()
            || self.results.current().is_none()
            || selection.checked.is_empty()
            || self.editing_checked()
            || self.editor.saving
            || self.classification.form.is_some()
        {
            return;
        }
        let ids = selection.checked.iter().copied().collect();
        self.send_action(Command::MoveToTrash(ids), "moved", cx);
    }

    pub(super) fn restore_checked(&mut self, cx: &mut Context<Self>) {
        if self.query.in_trash()
            && self.results.current().is_some()
            && let Some(entries) = self.classification.selection.trash_targets()
        {
            self.send_action(Command::Restore(entries), "restored", cx);
        }
    }

    pub(super) fn delete_confirmed(&mut self, cx: &mut Context<Self>) {
        if self.query.in_trash()
            && !self.editing_checked()
            && self.results.current().is_some()
            && let Some(entries) = self.classification.selection.confirm_delete()
        {
            self.send_action(Command::DeletePermanently(entries), "deleted", cx);
        }
    }

    /// Queue a validated row or sidebar action through the same busy and feedback state.
    pub(super) fn send_action(
        &mut self,
        command: Command,
        message: &'static str,
        cx: &mut Context<Self>,
    ) {
        if self.classification.busy() || self.unavailable {
            return;
        }
        match self.send(command) {
            Ok(()) => {
                self.classification.pending = Some(message);
                self.classification.feedback = None;
            }
            Err(_) => self.classification.feedback = Some(Err("action-failed")),
        }
        cx.notify();
    }

    pub(super) fn action_done(&mut self, result: Result<(), Failure>, cx: &mut Context<Self>) {
        let Some(message) = self.classification.pending.take() else {
            return;
        };
        if result.is_ok() {
            crate::config::changes::changed(&self.database);
            self.classification.form = None;
        }
        self.classification.feedback =
            Some(result.map(|()| message).map_err(|failure| match failure {
                Failure::DuplicateName => "duplicate-name",
                Failure::InvalidName => "invalid-name",
                Failure::Conflict | Failure::NotFound if self.classification.form.is_some() => {
                    "label-conflict"
                }
                Failure::Conflict | Failure::NotFound => "selection-conflict",
                _ => failure.message("action-failed"),
            }));
        if matches!(result, Ok(_) | Err(Failure::Conflict | Failure::NotFound)) {
            self.reload_in_place(cx);
        }
        cx.notify();
    }
}
