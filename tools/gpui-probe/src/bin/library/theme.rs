//! Shared application palette for GPUI controls and custom library surfaces.
use crate::{config::AppConfig, fonts, view};
use gpui::{App, Rgba, rgb as raw};
use gpui_kit::component::{Theme, ThemeMode};
use serde::{Deserialize, Serialize};
use std::cell::Cell;

pub(super) const TOAST_SURFACE: u32 = 0xeaf3ff;
pub(super) const TOAST_BORDER: u32 = 0x73889f;

/// Device preference. Existing configurations always start in light mode.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    #[default]
    Light,
    Dark,
}

// All application windows render on the GPUI thread. Custom paint helpers
// without an App context must follow the same mode as the component theme.
thread_local! {
    static CURRENT: Cell<Mode> = const { Cell::new(Mode::Light) };
}

impl Mode {
    pub(crate) fn is_light(&self) -> bool {
        *self == Self::Light
    }

    fn activate(self) {
        CURRENT.set(self);
    }
}

/// Apply the device preference at startup and after a successful save.
/// GPUI reloads its entire theme, including typography, on a mode change.
pub(crate) fn install(config: &AppConfig, cx: &mut App) {
    let mode = match config.theme {
        Mode::Light => ThemeMode::Light,
        Mode::Dark => ThemeMode::Dark,
    };
    config.theme.activate();
    Theme::change(mode, None, cx);
    let family = fonts::for_display(&config.font_family, cx);
    Theme::update(cx, |theme| {
        // Keep focus without repainting the window indefinitely.
        theme.cursor_blink = theme
            .cursor_blink
            .with_idle_timeout(std::time::Duration::from_secs(3));
        theme.font_family = family;
        set_palette(theme);
    });
}

/// Resolve a UI color without modifying any document, image or PDF pixels.
pub(crate) fn rgb(light: u32) -> Rgba {
    if CURRENT.get().is_light() {
        return raw(light);
    }
    // Each group represents one role in the existing light palette. Avoid
    // inverting bytes: dark backgrounds need independent, brighter text.
    raw(match light {
        TOAST_SURFACE => 0x253b53,
        TOAST_BORDER => 0x89a6c4,
        0xffffff => 0x1b2735,            // Panels and cards
        0xf5f8fa | 0xdce4e7 => 0x111a25, // Window and document surround
        0xf9fbfb | 0xeaf0f3 => 0x202e3d, // Toolbars and tracks
        view::HOVER | 0xf0f5f7 => 0x26384b,
        view::TINT | 0xe8f1f7 => 0x1a3e63,
        0xdce3e8 | 0xe5e9ed => 0x3d5064, // Borders
        view::HANDLE | 0xafc0c9 => 0x7fa7ce,
        0x1c303f | 0x243846 | 0x24394a => 0xe2ebf5, // Body
        0x566976 | 0x465b68 => 0xb1c2d5,            // Secondary labels
        view::ACCENT => 0x8cc6ff,
        view::DANGER | view::ERROR | 0xa13b21 => 0xff9eaa,
        0xfff4ef => 0x492634, // Destructive confirmation
        0xffedbe | 0xfff6e9 | 0xfff7e6 => 0x45351e,
        0x935319 | 0x97511e => 0xffce82,
        _ => light,
    })
}

fn set_palette(theme: &mut Theme) {
    if theme.is_dark() {
        // Status text, outlines and selection marks need a brighter accent
        // than the navy and red fills behind white button labels.
        theme.background = rgb(0xffffff).into();
        theme.foreground = rgb(0x1c303f).into();
        theme.border = rgb(0xdce3e8).into();
        theme.muted_foreground = rgb(0x566976).into();
        theme.popover = theme.background;
        theme.popover_foreground = theme.foreground;
        theme.accent = rgb(view::HOVER).into();
        theme.accent_foreground = theme.foreground;
        theme.list_active = rgb(view::TINT).into();
        theme.list_hover = theme.accent;
        theme.primary = rgb(view::ACCENT).into();
        theme.primary_hover = raw(0xb6dcff).into();
        theme.primary_active = raw(0x61abf8).into();
        theme.primary_foreground = raw(0x102238).into();
        theme.danger = rgb(view::DANGER).into();
        theme.danger_hover = raw(0xffbec4).into();
        theme.danger_active = raw(0xff8994).into();
        theme.danger_foreground = raw(0x32101b).into();
        theme.button_primary = raw(0x125d9f).into();
        theme.button_primary_hover = raw(0x166bb1).into();
        theme.button_primary_active = raw(view::ACCENT).into();
        theme.button_danger = raw(0xbc2336).into();
        theme.button_danger_hover = raw(0xd12d42).into();
        theme.button_danger_active = raw(view::ERROR).into();
    } else {
        theme.primary = raw(view::ACCENT).into();
        theme.primary_hover = raw(0x003c78).into();
        theme.primary_active = raw(0x002f5e).into();
        theme.primary_foreground = raw(0xffffff).into();
        theme.danger = raw(view::DANGER).into();
        theme.danger_hover = raw(0xce0017).into();
        theme.danger_active = raw(view::ERROR).into();
        theme.danger_foreground = theme.primary_foreground;
        theme.button_danger = theme.danger;
        theme.button_danger_hover = theme.danger_hover;
        theme.button_danger_active = theme.danger_active;
        theme.button_primary = theme.primary;
        theme.button_primary_hover = theme.primary_hover;
        theme.button_primary_active = theme.primary_active;
    }
    theme.ring = theme.primary;
    theme.button_primary_foreground = raw(0xffffff).into();
    theme.button_danger_foreground = theme.button_primary_foreground;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Rgba) -> f32 {
        let linear = |c: f32| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    fn assert_contrast(a: Rgba, b: Rgba, minimum: f32) {
        let (x, y) = (luminance(a), luminance(b));
        let ratio = (x.max(y) + 0.05) / (x.min(y) + 0.05);
        assert!(ratio >= minimum, "contrast {ratio} for {a:?}, {b:?}");
    }

    #[test]
    fn feedback_toast_has_a_distinct_edge_and_readable_content_in_both_modes() {
        for mode in [Mode::Light, Mode::Dark] {
            mode.activate();
            let surface = rgb(TOAST_SURFACE);
            assert_ne!(surface, rgb(0xffffff));
            assert_contrast(rgb(view::INK), surface, 4.5);
            assert_contrast(rgb(TOAST_BORDER), surface, 3.);
            assert_contrast(rgb(TOAST_BORDER), rgb(0xffffff), 3.);
        }
        Mode::Light.activate();
    }

    #[test]
    fn dark_controls_use_contrasting_lancet_fills_and_a_visible_focus_ring() {
        Mode::Dark.activate();
        let mut theme = Theme::default();
        theme.mode = ThemeMode::Dark;
        set_palette(&mut theme);
        assert_eq!(theme.primary, theme.ring);
        assert_contrast(theme.background.into(), theme.ring.into(), 3.);
        assert_contrast(theme.background.into(), theme.danger.into(), 4.5);
        for button in [
            theme.button_primary,
            theme.button_primary_hover,
            theme.button_primary_active,
            theme.button_danger,
            theme.button_danger_hover,
            theme.button_danger_active,
        ] {
            assert_contrast(button.into(), raw(0xffffff), 4.5);
        }
        Mode::Light.activate();
    }

    #[test]
    fn dark_text_and_focus_remain_legible_on_dialogs_and_selected_rows() {
        Mode::Dark.activate();
        for surface in [0xffffff, 0xf5f8fa, 0xf1f6fd, 0xe5f0fc] {
            assert!(luminance(rgb(surface)) < 0.09);
            for text in [0x1c303f, 0x566976, 0x00468b, 0xad002a] {
                assert_contrast(rgb(surface), rgb(text), 4.5);
            }
            assert_contrast(rgb(surface), rgb(0xbad4f1), 3.);
        }
        for warning in [0xfff6e9, 0xffedbe, 0xfff7e6] {
            assert_contrast(rgb(warning), rgb(0x935319), 4.5);
        }
        Mode::Light.activate();
        for original in [0xffffff, 0xf5f8fa, 0x00468b, 0xed0000] {
            assert_eq!(rgb(original), gpui::rgb(original));
        }
    }

    #[test]
    fn lancet_buttons_and_focus_use_the_same_palette_across_dialogs() {
        let mut theme = Theme::default();
        set_palette(&mut theme);
        assert_eq!(theme.primary, raw(0x00468b).into());
        assert_eq!(theme.primary, theme.button_primary);
        assert_eq!(theme.primary, theme.ring);
        assert_eq!(theme.danger, raw(0xed0000).into());
        assert_eq!(theme.danger, theme.button_danger);
        for (normal, hover, active, foreground) in [
            (
                theme.primary,
                theme.button_primary_hover,
                theme.button_primary_active,
                theme.button_primary_foreground,
            ),
            (
                theme.danger,
                theme.button_danger_hover,
                theme.button_danger_active,
                theme.button_danger_foreground,
            ),
        ] {
            assert_eq!(foreground, raw(0xffffff).into());
            assert!(normal.l > hover.l && hover.l > active.l);
        }
    }
}
