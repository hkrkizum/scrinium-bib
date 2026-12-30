//! Confirm the exact reviewed replacement. A dismissed warning or picker
//! leaves both files and the association untouched.
use super::{Action, Context, Files, PromptButton, PromptLevel, RelinkReview, Window, text};

impl Files {
    pub(super) fn confirm_relink(
        &mut self,
        review: RelinkReview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preserve = review.preserves_copy();
        let (warning, label) = if preserve {
            ("relink-managed-warning", "relink-keep")
        } else {
            ("relink-different-warning", "relink-confirm")
        };
        let mut choices = vec![
            PromptButton::cancel(text("cancel")),
            PromptButton::new(text(label)),
        ];
        if preserve {
            choices.push(PromptButton::new(text("relink-save")));
        }
        let message = if review.damaged() {
            crate::ui::label("recovery36-damaged-pdf")
        } else {
            text(warning)
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("{}   {}", text("relink-title"), review.original().name),
            Some(message),
            &choices,
            cx,
        );
        self.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let answer = answer.await.ok();
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match answer {
                    Some(1) => this.start(Action::Replace(review), window, cx),
                    Some(2) if preserve => this.pick_previous(review, window, cx),
                    _ => cx.notify(),
                }
            });
        })
        .detach();
    }

    fn pick_previous(&mut self, review: RelinkReview, window: &mut Window, cx: &mut Context<Self>) {
        let Some(directory) = self.db.parent() else {
            self.message = text("relink-save-error").to_owned();
            cx.notify();
            return;
        };
        let pending = cx.prompt_for_new_path(directory, Some("previous.pdf"));
        self.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let result = pending.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(Ok(Some(path))) => {
                        this.start(Action::SavePrevious(review, path), window, cx)
                    }
                    Ok(Ok(None)) => cx.notify(),
                    _ => {
                        this.message = text("relink-save-error").to_owned();
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}
