//! Escape belongs to the innermost control before its containing window.
use gpui::{App, Context, InputPreference, KeystrokeEvent, Window};
use gpui_kit::component::{WindowExt as _, input::AnyInputState};

fn plain_escape(event: &KeystrokeEvent) -> bool {
    event.keystroke.key == "escape"
        && !event.keystroke.modifiers.modified()
        && event.input_preference == InputPreference::KeyBindings
        && event.action.is_none()
}

/// Leave Escape to the IME before an input can unmark text and propagate the
/// same key to the dialog's default Cancel action.
pub(crate) fn protect_composition(cx: &mut App) {
    cx.intercept_keystrokes(|event, window, cx| {
        if !plain_escape(event) {
            return;
        }
        let composing = match window.focused_input(cx) {
            Some(AnyInputState::Input(input)) => input.read(cx).is_composing(),
            Some(AnyInputState::Textarea(input)) => input.read(cx).is_composing(),
            Some(AnyInputState::Editor(input)) => input.read(cx).is_composing(),
            _ => false,
        };
        if composing {
            cx.stop_propagation();
        }
    })
    .detach();
}

/// Register a fallback for one auxiliary window, including when nothing has
/// focus. GPUI resolves focused inputs, menus and dialogs before observers.
pub(crate) fn on_escape<T: 'static>(
    window: &Window,
    cx: &mut Context<T>,
    dismiss: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
) {
    let id = window.window_handle().window_id();
    let view = cx.weak_entity();
    let subscription = App::observe_keystrokes(cx, move |event, window, cx| {
        if plain_escape(event)
            && window.window_handle().window_id() == id
            && !window.has_active_prompt()
            && !window.has_active_dialog(cx)
            && let Some(view) = view.upgrade()
        {
            view.update(cx, |this, cx| dismiss(this, window, cx));
        }
    });
    cx.on_release(move |_, _| drop(subscription)).detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dismisses_only_an_unclaimed_plain_escape() {
        let mut event = KeystrokeEvent {
            keystroke: gpui::Keystroke {
                key: "enter".into(),
                ..Default::default()
            },
            input_preference: InputPreference::KeyBindings,
            action: None,
            context_stack: Vec::new(),
        };
        assert!(!plain_escape(&event));
        event.keystroke.key = "escape".into();
        assert!(plain_escape(&event));
        event.keystroke.modifiers.shift = true;
        assert!(!plain_escape(&event));
        event.keystroke.modifiers.shift = false;
        event.input_preference = InputPreference::CharacterInput;
        assert!(!plain_escape(&event));
        event.input_preference = InputPreference::KeyBindings;
        event.action = Some(Box::new(gpui_kit::base::actions::Cancel));
        assert!(!plain_escape(&event));
    }
}
