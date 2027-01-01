//! One decision per draft. The worker, not the button click, completes a save.
#[cfg(test)]
mod tests;

use crate::ui::{
    Draft, Editor, Event, FormError, LibraryView, backups, label, libraries, worker::Scope,
};
use gpui::{App, Context, Window, prelude::*, px};
use gpui_kit::component::{
    Disableable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
};
use reference_domain::{Reference, ReferenceKind};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Leave {
    Close,
    Switch,
    Editor,
    Label,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Subject {
    Edit,
    Registration,
    Label,
}

#[derive(Debug, Eq, PartialEq)]
enum Decision {
    Finish,
    Wait,
    Ask(Subject),
}

#[derive(Default)]
struct Drafts {
    // None means the registration form is current, Some(false) an unchanged edit.
    edit: Option<bool>,
    registration: bool,
    label: bool,
    composing: bool,
    busy: bool,
}

impl Drafts {
    fn decide(&self, intent: Leave) -> Decision {
        if self.busy || self.composing {
            return Decision::Wait;
        }
        if intent != Leave::Label {
            if self.edit == Some(true) {
                return Decision::Ask(Subject::Edit);
            }
            if self.registration && (intent != Leave::Editor || self.edit.is_none()) {
                return Decision::Ask(Subject::Registration);
            }
        }
        if self.label && intent != Leave::Editor {
            return Decision::Ask(Subject::Label);
        }
        Decision::Finish
    }
}

fn registration_changed(draft: Result<Draft, FormError>, kind: ReferenceKind) -> bool {
    !draft.is_ok_and(|d| {
        d == Draft {
            kind: Some(kind),
            ..Draft::default()
        }
    })
}

fn label_changed(original: Option<&str>, text: &str) -> bool {
    original.unwrap_or_default() != text
}

fn complete(
    pending: &mut Option<(Subject, Leave)>,
    target: Subject,
    success: bool,
) -> Option<Leave> {
    if pending.is_some_and(|(subject, _)| subject == target) {
        return pending.take().filter(|_| success).map(|(_, intent)| intent);
    }
    None
}

impl Editor {
    pub(super) fn changed_from(&self, original: &Reference, cx: &App) -> bool {
        !self
            .draft(cx)
            .is_ok_and(|draft| draft == Draft::from(original))
    }
}

impl LibraryView {
    fn drafts(&self, cx: &App) -> Drafts {
        let registration = self
            .editing
            .as_ref()
            .map_or(&self.editor, |s| &s.registration);
        let form = self.classification.form.as_ref();
        Drafts {
            edit: self
                .editing
                .as_ref()
                .map(|s| self.editor.changed_from(&s.original, cx)),
            registration: registration_changed(registration.draft(cx), registration.initial_kind),
            label: form.is_some_and(|f| {
                label_changed(
                    f.original.as_ref().map(|l| l.name.as_str()),
                    &f.input.read(cx).value(),
                )
            }),
            composing: self.editor.composing(cx)
                || self
                    .editing
                    .as_ref()
                    .is_some_and(|s| s.registration.composing(cx))
                || form.is_some_and(|f| f.input.read(cx).is_composing()),
            busy: self.editor.saving || self.classification.busy() || self.verifying_index,
        }
    }

    /// Checked again after the chooser validates a database in the background.
    pub(crate) fn can_switch(&self, cx: &App) -> bool {
        self.copying == 0
            && !backups::busy()
            && !super::dock::has_tabs(cx)
            && self.drafts(cx).decide(Leave::Switch) == Decision::Finish
    }

    pub(super) fn finished_save(&mut self, event: &Event) -> Option<Leave> {
        let (target, ok) = match event {
            Event::Registered(result) => (Subject::Registration, result.is_ok()),
            Event::Edited(result) => (Subject::Edit, result.is_ok()),
            Event::LabelSaved(result) => (Subject::Label, result.is_ok()),
            Event::OpenFailed(_) => {
                self.after_save = None;
                return None;
            }
            _ => return None,
        };
        complete(&mut self.after_save, target, ok)
    }

    pub(super) fn allow_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.check_leave(Leave::Close, window, cx)
    }

    fn check_leave(&self, intent: Leave, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if window.has_active_prompt() || window.has_active_dialog(cx) {
            return false;
        }
        let mut drafts = self.drafts(cx);
        let leaving = matches!(intent, Leave::Close | Leave::Switch);
        if leaving {
            drafts.busy |= self.copying != 0
                || backups::busy()
                || cx.windows().len() > 1
                || super::dock::has_tabs(cx);
        }
        match drafts.decide(intent) {
            Decision::Finish => return true,
            Decision::Wait => {
                let key = if drafts.composing {
                    "leave-ime"
                } else {
                    "leave-busy"
                };
                window.push_notification(crate::ui::feedback::Toast::warning(label(key)), cx);
            }
            Decision::Ask(subject) => {
                let more = leaving
                    && match subject {
                        Subject::Edit => drafts.registration || drafts.label,
                        Subject::Registration => drafts.label,
                        Subject::Label => false,
                    };
                self.ask(subject, intent, more, window, cx);
            }
        }
        false
    }

    pub(super) fn request_leave(
        &mut self,
        intent: Leave,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.check_leave(intent, window, cx) {
            self.finish_leave(intent, window, cx);
        }
    }

    fn finish_leave(&mut self, intent: Leave, window: &mut Window, cx: &mut Context<Self>) {
        match intent {
            Leave::Close => window.remove_window(),
            Leave::Switch => libraries::manage(cx.weak_entity(), cx),
            Leave::Editor => {
                let editing = self.editing.is_some();
                self.reset_editor(window, cx);
                if editing {
                    self.show_selection(window, cx);
                    self.list_focus.focus(window, cx);
                }
            }
            Leave::Label => {
                self.classification.form = None;
                self.classification.feedback = None;
                cx.notify();
            }
        }
    }

    fn reveal_draft(&mut self, subject: Subject, window: &mut Window, cx: &mut Context<Self>) {
        if self.query.in_trash() {
            self.switch_scope(Scope::All, cx);
        }
        match subject {
            Subject::Edit => self.resume_edit(window, cx),
            Subject::Registration => {
                // A changed edit always receives its own decision first.
                if self.editing.is_some() {
                    self.reset_editor(window, cx);
                }
                self.new_registration(window, cx);
            }
            Subject::Label => {
                self.reveal_sidebar(cx);
                if let Some(form) = &self.classification.form {
                    form.input.update(cx, |field, cx| field.focus(window, cx));
                }
                cx.notify();
            }
        }
    }

    fn answer(
        &mut self,
        subject: Subject,
        intent: Leave,
        answer: Answer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.close_dialog(cx);
        // Never discard a different target if a worker response arrived first.
        if self.drafts(cx).decide(intent) != Decision::Ask(subject) {
            return;
        }
        if answer == Answer::Discard {
            if subject == Subject::Registration && self.editing.is_some() {
                // Resume the parked form behind an unchanged edit.
                self.reset_editor(window, cx);
            }
            let target = if subject == Subject::Label {
                Leave::Label
            } else {
                Leave::Editor
            };
            self.finish_leave(target, window, cx);
            if matches!(intent, Leave::Close | Leave::Switch) {
                self.request_leave(intent, window, cx);
            }
            return;
        }
        self.reveal_draft(subject, window, cx);
        if answer == Answer::Save {
            if subject == Subject::Label {
                self.save_label(cx);
            } else {
                self.save(cx);
            }
            if matches!(intent, Leave::Close | Leave::Switch)
                && (self.editor.saving || self.classification.busy())
            {
                self.after_save = Some((subject, intent));
            }
        }
    }

    fn ask(
        &self,
        subject: Subject,
        intent: Leave,
        more: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = match subject {
            Subject::Edit => "leave-edit",
            Subject::Registration => "leave-register",
            Subject::Label => "leave-label",
        };
        let question = match intent {
            Leave::Close => "leave-close",
            Leave::Switch => "leave-switch",
            _ => "leave-cancel",
        };
        let owner = cx.entity();
        let unavailable = self.unavailable;
        window.open_dialog(cx, move |dialog, _, _| {
            let button = |key: &'static str, answer| {
                let owner = owner.clone();
                Button::new(key)
                    .label(label(key))
                    .on_click(move |_, window, cx| {
                        owner.update(cx, |this, cx| {
                            this.answer(subject, intent, answer, window, cx)
                        });
                    })
            };
            dialog
                .title(label("leave-title"))
                .centered()
                .w(px(492.))
                .overlay_closable(false)
                .child(format!("{}{}", label(title), label(question)))
                .when(more, |d| d.child(label("leave-more")))
                .child(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .child(
                            button("leave-save", Answer::Save)
                                .tab_index(1)
                                .primary()
                                .disabled(unavailable),
                        )
                        .child(
                            button("leave-discard", Answer::Discard)
                                .tab_index(2)
                                .danger(),
                        )
                        .child(button("leave-return", Answer::Return).outline()),
                )
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    Save,
    Discard,
    Return,
}
