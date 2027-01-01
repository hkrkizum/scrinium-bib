//! Escape belongs to the innermost control before its containing window.
use gpui::{App, Context, EntityId, Global, InputPreference, KeystrokeEvent, Window, WindowId};
use gpui_kit::component::{WindowExt as _, input::AnyInputState};

/// Override the creation window only while a view is hosted elsewhere.
/// A hidden tab must never handle another tab's Escape.
#[derive(Default)]
pub(crate) struct Hosts {
    pub active: std::collections::HashMap<EntityId, Option<WindowId>>,
    pub visible: std::collections::HashMap<EntityId, Option<gpui::AnyWindowHandle>>,
}

/// Only the active group receives unscoped shortcuts.
pub(crate) fn active(key: EntityId, origin: WindowId, window: &Window, cx: &App) -> bool {
    cx.try_global::<Hosts>()
        .and_then(|h| h.active.get(&key).copied())
        .unwrap_or(Some(origin))
        == Some(window.window_handle().window_id())
}

/// Both groups remain visible while split. An inactive tab has no host.
pub(crate) fn visible(
    key: EntityId,
    origin: gpui::AnyWindowHandle,
    cx: &App,
) -> Option<gpui::AnyWindowHandle> {
    cx.try_global::<Hosts>()
        .and_then(|h| h.visible.get(&key).copied())
        .unwrap_or(Some(origin))
}
impl Global for Hosts {}

/// Debug builds record only fixed event names in a performance test's private directory.
pub(crate) fn trace(_event: &'static str) {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("SCRINIUM_PERF_TRACE")
        && let Ok(mut file) = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
    {
        use std::io::Write as _;
        let _ = file.write_all(format!("{_event}\n").as_bytes());
    }
}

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
    let key = cx.entity_id();
    trace("+subscription");
    let subscription = App::observe_keystrokes(cx, move |event, window, cx| {
        if plain_escape(event)
            && active(key, id, window, cx)
            && !window.has_active_prompt()
            && !window.has_active_dialog(cx)
            && let Some(view) = view.upgrade()
        {
            view.update(cx, |this, cx| dismiss(this, window, cx));
        }
    });
    cx.on_release(move |_, cx| {
        drop(subscription);
        trace("-subscription");
        if cx.has_global::<Hosts>() {
            let hosts = cx.global_mut::<Hosts>();
            hosts.active.remove(&key);
            hosts.visible.remove(&key);
        }
    })
    .detach();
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
