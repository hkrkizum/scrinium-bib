//! The Windows clipboard holds a safe HTML fragment and Unicode text together.
pub(crate) use crate::contracts::{Copies, KeyCopy};
use gpui::{App, ClipboardItem, Context, Div, Empty, Stateful, Window, prelude::*};
use gpui_kit::{
    base::{Root, RootPlugin},
    component::input::{Copy, Cut},
};

#[derive(Default)]
struct ClipboardState(Copies);

impl gpui::Global for ClipboardState {}

/// Observe built-in clipboard actions in every window, including dialog inputs.
pub(crate) fn init(cx: &mut App) {
    Root::register_plugin(cx, |_, _| ClipboardActions);
}

struct ClipboardActions;

impl Render for ClipboardActions {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl RootPlugin for ClipboardActions {
    fn style(&self, surface: &mut Stateful<Div>, _: &mut Window, _: &mut App) {
        // Keyboard and context-menu actions share this dispatch path. Let GPUI
        // handle the selection and any cut without reading the clipboard.
        let events = surface.interactivity();
        events.capture_action(|_: &Copy, _, cx| copies(cx).invalidate());
        events.capture_action(|_: &Cut, _, cx| copies(cx).invalidate());
    }

    fn has_open_layers(&self, _: &App) -> bool {
        false
    }
}

/// Track the latest library copy across all application windows.
pub(crate) fn copies(cx: &mut App) -> &mut Copies {
    &mut cx.default_global::<ClipboardState>().0
}

/// A synchronous copy takes precedence over queued work.
pub(crate) fn plain(text: String, cx: &mut App) {
    copies(cx).invalidate();
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

/// Copy renderer output. True means both rich and plain formats were written.
pub(crate) fn copy(plain: String, html: String, cx: &mut App) -> bool {
    copies(cx).invalidate();
    send(plain, &html, write_rich, |text| {
        cx.write_to_clipboard(ClipboardItem::new_string(text))
    })
}

fn send(
    plain: String,
    html: &str,
    rich: impl FnOnce(&str, &str) -> bool,
    fallback: impl FnOnce(String),
) -> bool {
    if !html.is_empty() && !html.contains('\0') && !plain.contains('\0') && rich(&plain, html) {
        return true;
    }
    // A failed native attempt must release the clipboard before GPUI retries.
    fallback(plain);
    false
}

#[cfg(not(windows))]
fn write_rich(_: &str, _: &str) -> bool {
    false
}

#[cfg(any(windows, test))]
fn windows_text(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

#[cfg(windows)]
fn write_rich(plain: &str, html: &str) -> bool {
    use clipboard_win::{Clipboard, empty, formats::Html, options::NoClear, raw};

    let Some(format) = Html::new() else {
        return false;
    };
    let plain = windows_text(plain);
    let Ok(_guard) = Clipboard::new_attempts(10) else {
        return false;
    };
    // The most descriptive format goes first. The library supplies CF_HTML
    // byte offsets, then appends CF_UNICODETEXT without clearing the HTML.
    empty()
        .and_then(|()| raw::set_html(format.code(), html))
        .and_then(|()| raw::set_string_with(&plain, NoClear))
        .is_ok()
}

#[cfg(any(windows, test))]
fn allow_ci(opt_in: &str, actions: &str, runner: &str) -> std::io::Result<bool> {
    if opt_in != "1" {
        return Ok(false);
    }
    if actions != "true" || runner != "github-hosted" {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    Ok(true)
}

/// Exercise both native formats only on a disposable, opted-in Windows runner.
pub(crate) fn check_ci() -> std::io::Result<()> {
    #[cfg(windows)]
    if allow_ci(
        &std::env::var("SCRINIUM_TEST_STYLE_CLIPBOARD").unwrap_or_default(),
        &std::env::var("GITHUB_ACTIONS").unwrap_or_default(),
        &std::env::var("RUNNER_ENVIRONMENT").unwrap_or_default(),
    )? {
        use clipboard_win::{Clipboard, Unicode, formats::Html, get};
        use std::io::Error;

        let plain = "\u{65e5}\u{672c}\u{8a9e} 2\nStudy";
        let html = "<i>\u{65e5}\u{672c}\u{8a9e}</i> <sup>2</sup><br>Study";
        if !write_rich(plain, html) {
            return Err(Error::other("Could not publish both clipboard formats"));
        }
        let _guard =
            Clipboard::new_attempts(10).map_err(|_| Error::other("Clipboard unavailable"))?;
        let format = Html::new().ok_or_else(|| Error::other("Missing HTML format"))?;
        if !get::<String, _>(format).is_ok_and(|fragment| fragment == html)
            || !get::<String, _>(Unicode).is_ok_and(|text| text == windows_text(plain))
        {
            return Err(Error::other("Clipboard formats did not round trip"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_opted_in_hosted_jobs_may_replace_clipboard_contents() -> std::io::Result<()> {
        assert!(allow_ci("1", "true", "github-hosted")?);
        assert!(!allow_ci("", "true", "github-hosted")?);
        assert!(allow_ci("1", "", "github-hosted").is_err());
        assert!(allow_ci("1", "true", "self-hosted").is_err());
        assert!(allow_ci("1", "", "").is_err());
        Ok(())
    }

    #[test]
    fn a_successful_rich_write_does_not_erase_the_second_format() {
        let plain = "\u{4e00} 2\nStudy";
        let html = "<i>\u{4e00}</i> <sup>2</sup><br>Study";
        let mut fallback = None;
        let copied = send(
            plain.into(),
            html,
            |text, fragment| {
                assert_eq!(windows_text(text), "\u{4e00} 2\r\nStudy");
                assert_eq!(fragment, html);
                true
            },
            |value| fallback = Some(value),
        );
        assert!(copied);
        assert_eq!(fallback, None);
    }

    #[test]
    fn unavailable_rich_output_falls_back_to_exact_unformatted_unicode() {
        let plain = "\u{4e00} 2\r\nStudy";
        for html in ["<sup>2</sup>", "", "<i>\0</i>"] {
            let mut fallback = None;
            let copied = send(
                plain.into(),
                html,
                |text, _| {
                    assert_eq!(windows_text(text), plain);
                    assert_eq!(html, "<sup>2</sup>");
                    false
                },
                |value| fallback = Some(value),
            );
            assert!(!copied);
            assert_eq!(fallback.as_deref(), Some(plain));
        }
    }
}
