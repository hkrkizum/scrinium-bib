//! Word registration is per user and takes effect independently of Save.
use crate::{
    label,
    word::{self, Action},
};
use gpui::{Context, Div, PromptButton, PromptLevel, Window, div, prelude::*, px};
use gpui_kit::component::{Disableable as _, Sizable as _, button::Button, h_flex};

use super::{ACCENT, ERROR, Settings, heading, hint, rule};

impl Settings {
    pub(super) fn word_controls(&self, body: Div, cx: &Context<Self>) -> Div {
        let actions = [
            ("word-setup-check", Action::Check),
            ("word-setup-install", Action::Install),
            ("word-setup-remove", Action::Uninstall),
        ];
        body.child(heading("word-setup-title"))
            .child(hint("word-setup-note"))
            .child(
                div()
                    .w_full()
                    .text_size(px(13.))
                    .child(self.database.display().to_string()),
            )
            .child(h_flex().gap_2().children(actions.map(|(key, action)| {
                Button::new(key)
                    .small()
                    .outline()
                    .disabled(!self.loaded || self.busy || self.composing(cx))
                    .label(label(key))
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        panel.confirm_word(action, window, cx)
                    }))
            })))
            .child(hint("word-setup-how"))
            .child(rule())
    }

    fn confirm_word(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if !self.loaded || self.busy || self.composing(cx) {
            return;
        }
        self.busy = true;
        self.changed(cx);
        let (title, warning) = match action {
            Action::Install => ("word-setup-install", "word-setup-warning"),
            Action::Uninstall => ("word-setup-remove", "word-setup-remove-warning"),
            Action::Check => return self.start_word(action, window, cx),
        };
        let text = if matches!(action, Action::Install) {
            format!("{}\n{}", label(warning), self.database.display())
        } else {
            label(warning).to_owned()
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            label(title),
            Some(&text),
            &[
                PromptButton::cancel(label("cancel")),
                PromptButton::new(label(title)),
            ],
            cx,
        );
        cx.spawn_in(window, async move |panel, cx| {
            let confirmed = matches!(answer.await, Ok(1));
            // A closed dialog cannot authorize installation.
            let _ = panel.update_in(cx, |this, window, cx| {
                if confirmed {
                    this.start_word(action, window, cx);
                } else {
                    this.busy = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn start_word(&self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let db = self.database.clone();
        let task = cx.background_spawn(async move { word::manage(action, &db) });
        cx.spawn_in(window, async move |panel, cx| {
            let result = task.await;
            // A closed window no longer has a footer to receive the result.
            let _ = panel.update_in(cx, |this, _, cx| {
                this.busy = false;
                this.message = Some(match result {
                    Ok(message) => (message, ACCENT),
                    Err(message) => (message, ERROR),
                });
                cx.notify();
            });
        })
        .detach();
    }
}
