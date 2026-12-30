//! A transient status line and a consistent surface for native GPUI toasts.
use crate::policy::keymap::Action;
use crate::ui::{
    LibraryView, label,
    theme::{self, rgb},
};
use gpui::{App, Context, IntoElement, SharedString, Task, WeakEntity, div, prelude::*, px};
use gpui_kit::component::{h_flex, notification::Notification, tooltip::Tooltip};
use std::time::Duration;

const LIFETIME: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Dispatch {
    Requested(&'static str),
    Opened(&'static str),
    Failed(&'static str),
}

impl Dispatch {
    fn outcome(self, action: Action, ok: bool) -> Option<Self> {
        if self != Self::Requested(action.text()) {
            return None;
        }
        Some(if ok {
            Self::Opened(action.text())
        } else {
            Self::Failed(action.text())
        })
    }
}

/// Keep child windows independent of the owner. A late open must not replace a
/// subsequent command's result. Commands invoked through a menu need no success banner.
pub(super) fn observe_window<T: 'static, E: 'static>(
    owner: WeakEntity<LibraryView>,
    action: Action,
    task: Task<Result<T, E>>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        let ok = task.await.is_ok();
        let _ = owner.update(cx, |view, cx| view.window_result(action, ok, cx));
    })
    .detach();
}

pub(super) struct Flash {
    dispatch: Option<Dispatch>,
    result: Option<&'static str>,
    _dismiss: Task<()>,
}

// Opening a dialog is not the same as completing the work it offers.
fn immediate(action: Action, sorting: bool) -> Option<&'static str> {
    match action {
        Action::Find => Some("feedback-focused"),
        Action::New => Some("feedback-registering"),
        Action::Sort if !sorting => Some("feedback-sorted"),
        _ => None,
    }
}

fn line(
    chord: Option<String>,
    result: Option<&'static str>,
    dispatch: Option<Dispatch>,
    state: &'static str,
) -> String {
    if let Some(prefix) = chord {
        return prefix;
    }
    if let Some(key) = result {
        return crate::i18n::style_label(key).to_owned();
    }
    let (verb, key) = match dispatch {
        Some(Dispatch::Opened(key)) => ("feedback-opened", key),
        Some(Dispatch::Requested(key)) => ("feedback-requested", key),
        Some(Dispatch::Failed(key)) => ("feedback-open-failed", key),
        None => return label(state).to_owned(),
    };
    format!("{}  {}", label(verb), label(key))
}

impl LibraryView {
    fn flash(
        &mut self,
        dispatch: Option<Dispatch>,
        result: Option<&'static str>,
        cx: &mut Context<Self>,
    ) {
        let timer = cx.background_executor().timer(LIFETIME);
        // Replacing the task cancels the old timer, including for repeated copies.
        self.feedback = Some(Flash {
            dispatch,
            result,
            _dismiss: cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |view, cx| {
                    view.feedback = None;
                    cx.notify();
                });
            }),
        });
    }

    pub(super) fn dispatched(&mut self, action: Action, dialog: bool, cx: &mut Context<Self>) {
        if self.results.notice.is_none() {
            self.results.notice = immediate(action, !self.results.ready);
        }
        let pending = matches!(
            action,
            Action::Keys | Action::Cite | Action::Index | Action::Sort | Action::Save
        );
        if !pending && self.results.notice.is_none() {
            let verb = if dialog {
                Dispatch::Opened
            } else {
                Dispatch::Requested
            };
            self.flash(Some(verb(action.text())), None, cx);
        }
        cx.notify();
    }

    pub(super) fn window_result(&mut self, action: Action, ok: bool, cx: &mut Context<Self>) {
        let pending = self.feedback.as_ref().and_then(|f| f.dispatch);
        if let Some(message) = pending.and_then(|d| d.outcome(action, ok)) {
            self.flash(Some(message), None, cx);
        } else if self.feedback.is_none() && !ok {
            self.flash(Some(Dispatch::Failed(action.text())), None, cx);
        } else {
            return;
        }
        cx.notify();
    }

    fn state_label(&self) -> &'static str {
        if self.editor.saving {
            "saving"
        } else if self.results.reordering {
            "sorting"
        } else if self.verifying_index {
            "library-index-verifying"
        } else if self.style_session.copying {
            "styles-copying"
        } else if self.unavailable {
            "unavailable"
        } else if self.search_error.is_some() {
            "search-error"
        } else if !self.results.ready {
            "searching"
        } else {
            "feedback-ready"
        }
    }

    pub(super) fn status_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        // Consume the accepted result once. Do not extend its lifetime on repaint.
        if let Some(result) = self.results.notice.take() {
            self.flash(None, Some(result), cx);
        }
        let prefix = self.shortcuts.waiting();
        let waiting = prefix.is_some();
        let message = line(
            prefix,
            self.feedback.as_ref().and_then(|f| f.result),
            self.feedback.as_ref().and_then(|f| f.dispatch),
            self.state_label(),
        );
        h_flex()
            .w_full()
            .h(px(24.))
            .flex_shrink_0()
            .px_3()
            .border_t_1()
            .border_color(rgb(theme::LINE))
            .bg(rgb(if waiting { theme::TINT } else { 0xeaf0f3 }))
            .text_color(rgb(if waiting { theme::ACCENT } else { theme::INK }))
            .text_size(px(12.))
            .child(
                div()
                    .id("library-status")
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(message.clone())
                    .tooltip(move |window, cx| Tooltip::new(message.clone()).build(window, cx)),
            )
    }
}

// Preserve GPUI's typed icons, shadow, deduplication, close and timeout behavior.
// The rest of the application uses the native Notification builder unchanged.
pub(super) struct Toast;

impl Toast {
    fn surface(notice: Notification) -> Notification {
        notice
            .bg(rgb(crate::ui::theme::TOAST_SURFACE))
            .border_color(rgb(crate::ui::theme::TOAST_BORDER))
            .text_color(rgb(theme::INK))
    }

    pub(super) fn info(message: impl Into<SharedString>) -> Notification {
        Self::surface(Notification::info(message))
    }

    pub(super) fn success(message: impl Into<SharedString>) -> Notification {
        Self::surface(Notification::success(message))
    }

    pub(super) fn warning(message: impl Into<SharedString>) -> Notification {
        Self::surface(Notification::warning(message))
    }

    pub(super) fn error(message: impl Into<SharedString>) -> Notification {
        Self::surface(Notification::error(message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::keymap::Action;

    #[test]
    fn feedback_distinguishes_window_creation_from_accepting_its_command() {
        let opening = Dispatch::Requested("import-open");
        assert_eq!(
            opening.outcome(Action::Import, true),
            Some(Dispatch::Opened("import-open"))
        );
        assert_eq!(
            opening.outcome(Action::Import, false),
            Some(Dispatch::Failed("import-open"))
        );
        assert_eq!(opening.outcome(Action::Backup, true), None);
        assert_eq!(
            Dispatch::Opened("import-open").outcome(Action::Import, true),
            None
        );
    }

    #[test]
    fn feedback_reports_synchronous_outcomes_and_never_assumes_a_worker_succeeded() {
        assert_eq!(immediate(Action::Find, false), Some("feedback-focused"));
        assert_eq!(immediate(Action::New, false), Some("feedback-registering"));
        assert_eq!(immediate(Action::Sort, true), None);
        assert_eq!(immediate(Action::Sort, false), Some("feedback-sorted"));
        for action in [
            Action::Edit,
            Action::Save,
            Action::Cite,
            Action::Keys,
            Action::Index,
        ] {
            assert_eq!(immediate(action, false), None);
        }
    }

    #[test]
    fn feedback_chord_temporarily_overrides_status_and_results_override_dispatch() {
        let command = Some(Dispatch::Requested("shortcuts-copy"));
        let result = Some("keys-copied");
        let chord = Some("Ctrl+K".to_owned());
        assert_eq!(line(chord, result, command, "searching"), "Ctrl+K");
        assert_eq!(
            line(None, result, command, "searching"),
            label("keys-copied")
        );
        assert_eq!(
            line(None, Some("invalid-title"), command, "saving"),
            label("invalid-title")
        );
        assert_ne!(line(None, None, command, "searching"), label("keys-copied"));
        assert_eq!(line(None, None, None, "searching"), label("searching"));
    }
}
