//! UI fonts belong to this device and never change PDF text or citation styles.

use crate::policy::valid_family;
use gpui::{App, SharedString};

/// Preserve the existing Japanese Linux default and the native Windows UI font.
pub(crate) const DEFAULT_FAMILY: &str = if cfg!(target_os = "linux") {
    "BIZ UDPGothic"
} else {
    ".SystemUIFont"
};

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
