//! Device-local display preferences, independent of the active UI.
use serde::{Deserialize, Serialize};

/// Device preference. Existing configurations always start in light mode.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    #[default]
    Light,
    Dark,
}

impl Mode {
    pub(crate) fn is_light(&self) -> bool {
        *self == Self::Light
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Language {
    #[default]
    Ja,
    En,
}

impl Language {
    pub(crate) fn is_japanese(&self) -> bool {
        *self == Self::Ja
    }
}

/// Accept portable family names and the empty value for automatic selection.
pub(crate) fn valid_family(name: &str) -> bool {
    name.trim() == name && !name.contains(char::is_control) && name.chars().count() <= 256
}
