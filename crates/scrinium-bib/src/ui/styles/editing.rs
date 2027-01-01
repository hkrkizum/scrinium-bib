//! Preview and commit a new personal style revision as one transaction.

use super::{
    contract::{Action, Manager},
    editor::Draft,
    text::label,
};
pub(super) use crate::services::operations::formatting::editing::Session;
use gpui::{App, AppContext as _, Context, PromptButton, PromptLevel, Window};

impl Manager {
    pub(super) fn start_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(catalog) = self.catalog.clone() else {
            return;
        };
        if self.plan.is_some() || self.editor.is_some() {
            return;
        }
        self.busy = true;
        self.runtime.generation += 1;
        let selected = self.selected.clone();
        let job = cx.background_spawn(async move { Session::open(&catalog, &selected) });
        cx.spawn_in(window, async move |view, cx| {
            let result = job.await;
            // A closed window cannot consume this draft.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                cx.notify();
                let Ok(session) = result else {
                    this.status = label("style-readonly").into();
                    return;
                };
                let (options, layouts) = session.initial.clone();
                this.comparison = this.preview.take();
                this.editor = Some(Draft::new(options, layouts, window, cx));
                this.edit = Some(session);
                this.review = 0;
            });
        })
        .detach();
    }

    pub(super) fn compare(&mut self, cx: &mut Context<Self>) {
        let (Some(draft), Some(mut session), Some(catalog)) =
            (&self.editor, self.edit.clone(), self.catalog.clone())
        else {
            return;
        };
        let values = match draft.values(cx) {
            Ok(values) => values,
            Err(message) => {
                self.status = message;
                return;
            }
        };
        self.busy = true;
        self.preview = None;
        self.plan = None;
        session.compared = None;
        let job = cx.background_spawn(async move {
            let result = session.compare(&catalog, &values);
            (session, result, values)
        });
        cx.spawn(async move |view, cx| {
            let (mut session, result, values) = job.await;
            // Drop the comparison if its owner has closed.
            let _ = view.update(cx, move |this, cx| {
                this.busy = false;
                match result {
                    Ok(plan) => {
                        session.compared = Some(values);
                        this.plan = Some(plan);
                        this.refresh(cx);
                    }
                    Err(error) => {
                        this.status = super::editor::example_error(error);
                        if this.comparison.is_none() {
                            this.refresh(cx);
                        }
                    }
                }
                this.edit = Some(session);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn ready_to_save(&self, cx: &App) -> bool {
        !self.busy
            && self.plan.is_some()
            && self.preview.is_some()
            && self.comparison.is_some()
            && self
                .edit
                .as_ref()
                .and_then(|s| s.compared.as_ref())
                .is_some_and(|compared| {
                    self.editor
                        .as_ref()
                        .and_then(|d| d.values(cx).ok())
                        .as_ref()
                        == Some(compared)
                })
    }

    pub(super) fn finish_edit(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_none() {
            return;
        }
        if save {
            if self.ready_to_save(cx) {
                self.files(Action::Confirm, window, cx);
            }
            return;
        }
        if let (Some(draft), Some(session)) = (&self.editor, &self.edit)
            && draft.changed()
        {
            let answer = window.prompt(
                PromptLevel::Warning,
                label("style-unsaved"),
                Some(&session.title),
                &[
                    PromptButton::cancel(label("cancel")),
                    PromptButton::new(label("paper-discard")),
                ],
                cx,
            );
            self.busy = true;
            cx.spawn_in(window, async move |view, cx| {
                let discard = matches!(answer.await, Ok(1));
                // A closed manager has no editor left to dismiss.
                let _ = view.update_in(cx, |this, _, cx| {
                    this.busy = false;
                    if discard {
                        this.discard_edit(cx);
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        self.discard_edit(cx);
    }

    fn discard_edit(&mut self, cx: &mut Context<Self>) {
        self.editor = None;
        self.edit = None;
        self.plan = None;
        self.refresh(cx);
    }
}
