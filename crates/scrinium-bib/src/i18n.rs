//! Device UI language. Citation locales, stored data and query syntax are independent.
pub(crate) use crate::policy::Language;
use reference_domain::ReferenceKind;
use std::{
    collections::HashMap,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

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

    pub(crate) fn activate(self) {
        ENGLISH.store(self == Self::En, Ordering::Relaxed);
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
            LazyLock::new(|| dictionary(&[include_str!("ui/fields-en.tsv")]));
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
                static JA: LazyLock<Dictionary> = LazyLock::new(|| dictionary(&[$(include_str!(concat!("ui/", $prefix, "ja.tsv"))),+]));
                static EN: LazyLock<Dictionary> = LazyLock::new(|| dictionary(&[$(include_str!(concat!("ui/", $prefix, "en.tsv"))),+]));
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
catalog!(research, "research/");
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

/// Resolve a style control or a shared library caption.
pub(crate) fn style_label(key: &'static str) -> &'static str {
    styles(key).unwrap_or_else(|| label(key))
}

pub(crate) fn file_text(key: &'static str) -> &'static str {
    files(key).unwrap_or(key)
}

pub(crate) fn cleanup_warning(count: usize) -> String {
    if count == 0 {
        String::new()
    } else {
        format!(
            "{} {count}{}",
            file_text("cleanup-pending"),
            file_text("unit")
        )
    }
}
