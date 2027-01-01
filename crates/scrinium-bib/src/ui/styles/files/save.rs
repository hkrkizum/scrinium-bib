//! Confirm printing in the host window.
use super::{Format, Manager, Output, Picker};
use crate::ui::label;
use gpui::{Context, PromptButton, PromptLevel, Window};
impl Manager {
    pub(super) fn prompt_print(
        &mut self,
        output: Output,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = window.prompt(
            PromptLevel::Info,
            label("csl-print-title"),
            Some(label("csl-print-info")),
            &[
                PromptButton::cancel(label("cancel")),
                PromptButton::new(label("csl-print-choose")),
            ],
            cx,
        );
        self.busy = true;
        let generation = self.runtime.generation;
        cx.spawn_in(window, async move |view, cx| {
            let confirmed = matches!(answer.await, Ok(1));
            // Closing the manager cancels the prompt and all associated I/O.
            let _ = view.update_in(cx, |this, window, cx| {
                if generation != this.runtime.generation {
                    return;
                }
                this.busy = false;
                if confirmed && !this.discard_stale(cx) {
                    this.pick(Picker::Save(output, Format::Print), window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
