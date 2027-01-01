//! Localized presentation for settings and commands shared by independent views.
use crate::{
    contracts::SearchField,
    i18n::{Language, label},
    policy::keymap::{ALL, Keymap},
};

/// Localized caption and input hint for a search field.
pub(super) trait SearchLabels {
    fn labels(self) -> (&'static str, &'static str);
}

impl SearchLabels for SearchField {
    fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Advanced => ("advanced", "advanced-hint"),
            Self::Title => ("title", "search-title"),
            Self::Author => ("author", "search-author"),
            Self::Container => ("publication", "search-container"),
            Self::Year => ("year", "search-year"),
            Self::Doi => ("DOI", "search-doi"),
            Self::Pmid => ("PMID", "search-pmid"),
            Self::Abstract => ("abstract", "search-abstract"),
            Self::Tag => ("tag", "search-tag"),
            Self::CitationKey => ("key", "search-key"),
        }
    }
}

/// Display the current binding alongside a localized shortcut label.
pub(super) trait ShortcutLabel {
    fn display(&self, name: &'static str, fallback: &'static str) -> &str;
}

impl ShortcutLabel for Keymap {
    fn display(&self, name: &'static str, fallback: &'static str) -> &str {
        if let Some(&action) = ALL.iter().find(|a| a.text() == name) {
            let value = self.get(action);
            if value.is_empty() {
                label("cmd-unbound")
            } else {
                value
            }
        } else {
            label(fallback)
        }
    }
}

/// Synchronize GPUI controls with the selected language.
pub(super) trait InstallLanguage {
    fn install(self);
}

impl InstallLanguage for Language {
    fn install(self) {
        self.activate();
        gpui_kit::component::set_locale(match self {
            Self::Ja => "ja",
            Self::En => "en",
        });
    }
}
