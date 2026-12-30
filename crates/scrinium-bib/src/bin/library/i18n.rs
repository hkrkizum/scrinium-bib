//! Device UI language. Citation locales, stored data and query syntax are independent.
use reference_domain::ReferenceKind;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Language {
    #[default]
    Ja,
    En,
}

// Labels are also resolved on workers (for example when preparing a preview).
static ENGLISH: AtomicBool = AtomicBool::new(false);

impl Language {
    fn current() -> Self {
        if ENGLISH.load(Ordering::Relaxed) {
            Self::En
        } else {
            Self::Ja
        }
    }

    pub(crate) fn is_japanese(&self) -> bool {
        *self == Self::Ja
    }

    pub(crate) fn install(self) {
        ENGLISH.store(self == Self::En, Ordering::Relaxed);
        gpui_kit::component::set_locale(match self {
            Self::Ja => "ja",
            Self::En => "en",
        });
    }
}

pub(crate) fn kind_name(kind: ReferenceKind) -> &'static str {
    if Language::current() == Language::En {
        kind.name_en()
    } else {
        kind.name_ja()
    }
}

pub(crate) fn kind_choice(kind: ReferenceKind) -> String {
    if Language::current() == Language::En {
        kind.name_en().to_owned()
    } else {
        format!("{} / {}", kind.name_ja(), kind.name_en())
    }
}

pub(crate) fn field_name(key: &str) -> &str {
    if Language::current() == Language::En {
        static FIELDS: LazyLock<Dictionary> =
            LazyLock::new(|| dictionary(&[include_str!("fields-en.tsv")]));
        FIELDS.get(key).copied().unwrap_or(key)
    } else {
        reference_domain::field_name_ja(key)
    }
}

type Dictionary = HashMap<&'static str, &'static str>;

fn dictionary(files: &[&'static str]) -> Dictionary {
    files
        .iter()
        .flat_map(|file| file.lines())
        .filter_map(|line| line.split_once('\t'))
        .collect()
}

// Scopes may intentionally use different captions for the same short key.
// Cache only the dictionaries used and select the language at lookup time.
macro_rules! catalog {
    ($name:ident, $($prefix:literal),+ $(,)?) => {
        impl Language {
            fn $name(self, key: &str) -> Option<&'static str> {
                static JA: LazyLock<Dictionary> = LazyLock::new(|| dictionary(&[$(include_str!(concat!($prefix, "ja.tsv"))),+]));
                static EN: LazyLock<Dictionary> = LazyLock::new(|| dictionary(&[$(include_str!(concat!($prefix, "en.tsv"))),+]));
                let active = match self { Self::Ja => &JA, Self::En => &EN };
                active.get(key).copied()
            }
        }
        pub(crate) fn $name(key: &str) -> Option<&'static str> {
            Language::current().$name(key)
        }
    };
}

catalog!(
    shared,
    "",
    "editor-",
    "naming/",
    "projects/",
    "projects/record-",
    "projects/check-",
    "libraries/",
    "settings/",
    "saved_views/",
    "styles/main-",
    "styles/file-",
    "imports/",
    "layout/",
    "table/",
    "view/advanced/",
    "view/advanced/export-",
    "feedback-"
);
catalog!(backups, "backups/");
catalog!(duplicates, "duplicates/");
catalog!(files, "files-", "files/integrity-");
catalog!(reconcile, "imports/reconcile-");
catalog!(word, "word_panel/");
catalog!(find, "word_panel/find-");
catalog!(styles, "styles/view/");
catalog!(editor, "styles/editor/");
catalog!(batch, "styles/batch/");
catalog!(journals, "styles/journals/");
catalog!(recommend, "styles/recommend/");
catalog!(repository, "styles/repository/");

/// Resolve both captions without switching the running application's language.
pub(crate) fn translations(key: &'static str) -> [&'static str; 2] {
    [Language::Ja, Language::En].map(|lang| lang.shared(key).unwrap_or(key))
}

pub(crate) fn label(key: &'static str) -> &'static str {
    shared(key).unwrap_or(key)
}

use crate::{Editor, LibraryView};
use gpui::{Context, Window};

impl Editor {
    fn localize_inputs(&self, window: &mut Window, cx: &mut Context<LibraryView>) {
        let mut hint = |field: &crate::TextField, key| {
            field.input.update(cx, |input, cx| {
                input.set_placeholder(label(key), window, cx)
            });
        };
        hint(&self.title, "title-hint");
        hint(&self.key, "key-auto");
        for author in &self.authors {
            hint(&author.family, "family");
            hint(&author.given, "given");
            hint(&author.group, "organization");
        }
        self.abstract_text.update(cx, |input, cx| {
            input.set_placeholder(label("abstract-hint"), window, cx)
        });
    }
}

impl LibraryView {
    // Retain unsaved values, selection and IME state instead of recreating controls.
    pub(super) fn refresh_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.localize_inputs(window, cx);
        if let Some(editing) = &self.editing {
            editing.registration.localize_inputs(window, cx);
        }
        self.search.update(cx, |input, cx| {
            input.set_placeholder(label(self.query.field.labels().1), window, cx)
        });
        self.page_input.update(cx, |input, cx| {
            input.set_placeholder(
                label(crate::table::jump_hint(self.results.paged)),
                window,
                cx,
            )
        });
        if let Some(form) = &self.classification.form {
            let key = match form.kind {
                reference_domain::LabelKind::Tag => "tag-name",
                reference_domain::LabelKind::Collection => "collection-name",
            };
            form.input.update(cx, |input, cx| {
                input.set_placeholder(label(key), window, cx)
            });
        }
        if let crate::Panel::Preview(preview) = &self.inspector.panel {
            self.request_detail(preview.id, crate::Intent::Preview);
        }
    }
}
