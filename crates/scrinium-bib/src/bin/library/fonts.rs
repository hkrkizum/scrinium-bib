//! UI fonts belong to this device and never change PDF text or citation styles.

use gpui::{App, SharedString};

/// Preserve the existing Japanese Linux default and the native Windows UI font.
pub(crate) const DEFAULT_FAMILY: &str = if cfg!(target_os = "linux") {
    "BIZ UDPGothic"
} else {
    ".SystemUIFont"
};

/// Accept portable family names and the empty value for automatic selection.
pub(crate) fn valid_family(name: &str) -> bool {
    name.trim() == name && !name.contains(char::is_control) && name.chars().count() <= 256
}

/// Read the sorted, unique families from the platform text renderer.
pub(crate) fn installed(cx: &App) -> Vec<String> {
    cx.text_system()
        .all_font_names()
        .into_iter()
        .filter(|name| !name.is_empty() && valid_family(name))
        .collect()
}

/// Missing fonts can reappear after a settings transfer or a reinstall. Keep
/// the user's choice in the preferences even when rendering with the default.
pub(crate) fn resolve<'a>(name: &'a str, families: &[String]) -> &'a str {
    if families.iter().any(|family| family == name) {
        name
    } else {
        DEFAULT_FAMILY
    }
}

/// Avoid enumerating installed fonts at startup for the default setting.
pub(crate) fn for_display(name: &str, cx: &App) -> SharedString {
    if name.is_empty() {
        return DEFAULT_FAMILY.into();
    }
    resolve(name, &installed(cx)).to_owned().into()
}
