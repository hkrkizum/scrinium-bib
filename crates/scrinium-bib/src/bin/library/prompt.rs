//! Use one visual order on every platform, independently of default focus
//! and the response indices expected by Window::prompt callers.
use gpui::{
    App, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton, PromptButton,
    PromptLevel, PromptResponse, Role, SharedString, Window, div, fallback_prompt_renderer,
    prelude::*, px, rgba,
};
use gpui_kit::component::{
    ActiveTheme as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};

fn order(buttons: &[PromptButton]) -> Option<[usize; 2]> {
    let [first, second] = buttons else {
        return None;
    };
    match (first.is_cancel(), second.is_cancel()) {
        (true, false) => Some([1, 0]),
        (false, true) => Some([0, 1]),
        _ => None,
    }
}

/// Install before opening the first library window.
pub(super) fn install(cx: &mut App) {
    cx.set_prompt_builder(|level, message, detail, buttons, handle, window, cx| {
        let Some(indices) = order(buttons) else {
            return fallback_prompt_renderer(level, message, detail, buttons, handle, window, cx);
        };
        let [confirm, cancel] = indices.map(|index| Choice {
            index,
            label: buttons[index].label().clone(),
            focus: cx.focus_handle(),
        });
        let view = cx.new(|_| Confirmation {
            level,
            message: message.to_owned(),
            detail: detail.map(str::to_owned),
            confirm,
            cancel,
        });
        handle.with_view(view, window, cx)
    });
}

struct Choice {
    index: usize,
    label: SharedString,
    focus: FocusHandle,
}

struct Confirmation {
    level: PromptLevel,
    message: String,
    detail: Option<String>,
    confirm: Choice,
    cancel: Choice,
}

impl EventEmitter<PromptResponse> for Confirmation {}

impl Focusable for Confirmation {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        // Opening the prompt must never make Enter a destructive shortcut.
        self.cancel.focus.clone()
    }
}

impl Render for Confirmation {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |choice: &Choice| {
            let index = choice.index;
            Button::new(("prompt", index))
                .track_focus(&choice.focus)
                .label(choice.label.clone())
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(PromptResponse(index));
                    cx.stop_propagation();
                }))
        };
        let confirm = button(&self.confirm);
        let confirm = if self.level == PromptLevel::Info {
            confirm.primary()
        } else {
            confirm.danger()
        };
        let card = v_flex()
            .id("confirmation")
            .role(Role::AlertDialog)
            .aria_label(self.message.clone())
            .w_full()
            .max_w(px(520.))
            .gap_4()
            .p_5()
            .rounded_lg()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .font_family(cx.theme().font_family.clone())
            .child(
                v_flex()
                    .id("prompt-text")
                    .max_h(window.viewport_size().height * 0.55)
                    .overflow_y_scroll()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.message.clone()),
                    )
                    .children(self.detail.clone()),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(confirm)
                    .child(button(&self.cancel).outline()),
            );

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" if !event.keystroke.modifiers.modified() => {
                        cx.emit(PromptResponse(this.cancel.index));
                    }
                    "tab" => {
                        let next = if this.cancel.focus.is_focused(window) {
                            &this.confirm
                        } else {
                            &this.cancel
                        };
                        next.focus.focus(window, cx);
                    }
                    _ => return,
                }
                window.prevent_default();
                cx.stop_propagation();
            }))
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_is_on_the_right_without_changing_the_callers_response_codes() {
        let cancel = PromptButton::cancel("Cancel");
        let apply = PromptButton::new("Apply");
        assert_eq!(order(&[cancel.clone(), apply.clone()]), Some([1, 0]));
        assert_eq!(order(&[apply, cancel]), Some([0, 1]));
        assert_eq!(order(&[PromptButton::ok("OK")]), None);
    }
}
