//! UI state for classification, independent of the bibliography draft.
use gpui::{Context, Entity, Window, prelude::*};
use gpui_kit::component::input::InputState;
use reference_domain::{Label, LabelId, LabelKind};

use crate::{
    LibraryView, label,
    selection::Selection,
    worker::{Command, Failure},
};

/// An unfinished create or rename action.
pub(super) struct LabelForm {
    pub kind: LabelKind,
    pub original: Option<Label>,
    pub input: Entity<InputState>,
}

/// The latest catalog and the controls for updating it.
#[derive(Default)]
pub(super) struct Classification {
    pub labels: Vec<Label>,
    pub selection: Selection,
    pub form: Option<LabelForm>,
    pub busy: bool,
    pub feedback: Option<Result<&'static str, &'static str>>,
}

impl Classification {
    pub(super) fn renaming(&self) -> bool {
        self.form
            .as_ref()
            .is_some_and(|form| form.original.is_some())
    }
}

impl LibraryView {
    pub(super) fn filter_label(&mut self, id: Option<LabelId>, cx: &mut Context<Self>) {
        self.query.label = id;
        if self.classification.form.is_none() {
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
        if self.classification.busy || self.classification.form.is_some() || self.unavailable {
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
        self.send_classification(command, cx);
    }

    pub(super) fn change_links(&mut self, label: LabelId, assigned: bool, cx: &mut Context<Self>) {
        if self.results.current().is_none() || self.classification.form.is_some() {
            return;
        }
        let ids = self.classification.selection.targets(label, assigned);
        if !ids.is_empty() {
            self.send_classification(
                Command::SetMembership {
                    label,
                    ids,
                    assigned,
                },
                cx,
            );
        }
    }

    fn send_classification(&mut self, command: Command, cx: &mut Context<Self>) {
        if self.classification.busy || self.unavailable {
            return;
        }
        self.classification.busy = self.send(command).is_ok();
        self.classification.feedback = (!self.classification.busy).then_some(Err("label-failed"));
        cx.notify();
    }

    pub(super) fn classification_done(
        &mut self,
        result: Result<&'static str, Failure>,
        cx: &mut Context<Self>,
    ) {
        self.classification.busy = false;
        if result.is_ok() {
            self.classification.form = None;
        }
        self.classification.feedback = Some(result.map_err(|failure| match failure {
            Failure::DuplicateName => "duplicate-name",
            Failure::InvalidName => "invalid-name",
            Failure::Conflict | Failure::NotFound => "label-conflict",
            _ => "label-failed",
        }));
        if matches!(result, Ok(_) | Err(Failure::Conflict | Failure::NotFound)) {
            self.load(self.query.offset, cx);
        }
        cx.notify();
    }
}
