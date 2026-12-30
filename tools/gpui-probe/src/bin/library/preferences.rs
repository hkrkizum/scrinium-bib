//! Apply validated settings without replacing unsaved edits or active queries.
use std::{io, path::Path};

use gpui::{App, Context, Window};
use gpui_kit::component::WindowExt as _;
use reference_application::SearchSort;
use reference_domain::ReferenceKind;

use crate::{
    Draft, Editor, EditorSettings, LibraryView, SearchField, backups,
    config::{self, AppConfig, LibraryConfig, Preferences},
    label,
    layout::Layout,
};

impl AppConfig {
    pub(super) fn search(&self) -> SearchField {
        match self.search_field.as_str() {
            "author" => SearchField::Author,
            "journal" => SearchField::Container,
            "year" => SearchField::Year,
            "doi" => SearchField::Doi,
            "pmid" => SearchField::Pmid,
            "abstract" => SearchField::Abstract,
            "tag" => SearchField::Tag,
            "key" => SearchField::CitationKey,
            "advanced" => SearchField::Advanced,
            _ => SearchField::Title,
        }
    }
    pub(super) fn sort(&self) -> SearchSort {
        crate::config::order::startup(&self.default_sort).unwrap_or(SearchSort::Registration)
    }
}

impl LibraryConfig {
    /// Keep only the policy used by the library and preferences windows.
    /// Dialogs read named data on demand. Saving preferences inherits the
    /// latest on-disk tables under the settings lock.
    pub(super) fn for_window(self) -> Self {
        Self {
            config_version: self.config_version,
            key_template: self.key_template,
            pdf_template: self.pdf_template,
            copy_format: self.copy_format,
            style_id: self.style_id,
            style_title: self.style_title,
            style_revision: self.style_revision,
            style_locale: self.style_locale,
            external_pdf: self.external_pdf,
            default_kind: self.default_kind,
            ..Self::default()
        }
    }

    /// All three consumers share one validated snapshot. The large maps can
    /// be released before the first frame and are never cloned into a draft.
    pub(super) fn split_for_window(mut self, db: &Path) -> (Self, EditorSettings, Layout) {
        let editor =
            EditorSettings::from_editor(db, std::mem::take(&mut self.editor)).unwrap_or_default();
        let layout = Layout::from_list(db, self.list.take());
        (self.for_window(), editor, layout)
    }

    pub(super) fn blank(&self) -> Draft {
        Draft {
            kind: ReferenceKind::from_code(&self.default_kind),
            ..Draft::default()
        }
    }
}

fn warn(window: &mut Window, cx: &mut App) {
    window.push_notification(
        crate::feedback::Toast::warning(label("settings-warning")),
        cx,
    );
}
impl Preferences {
    pub(super) fn read_or_warn(
        db: &Path,
        window: &mut Window,
        cx: &mut App,
    ) -> (Self, EditorSettings, Layout) {
        let (app, library) = (config::app(), config::library(db));
        if app.is_err() || library.is_err() {
            warn(window, cx);
        }
        let (library, editor, layout) = match library {
            Ok(data) => data.split_for_window(db),
            Err(_) => (
                LibraryConfig::default(),
                EditorSettings::default(),
                Layout::defaults(db),
            ),
        };
        (
            Self {
                app: app.unwrap_or_default(),
                library,
            },
            editor,
            layout,
        )
    }
}

impl Editor {
    fn pristine(&self, cx: &App) -> bool {
        !self.saving
            && !self.composing(cx)
            && self.draft(cx).is_ok_and(|d| {
                d.title.is_empty()
                    && d.key.is_empty()
                    && d.year.is_empty()
                    && d.authors.is_empty()
                    && d.container_title.is_empty()
                    && d.doi.is_empty()
                    && d.pmid.is_empty()
                    && d.abstract_text.is_empty()
                    && d.metadata.is_empty()
            })
    }
}

impl LibraryView {
    pub(super) fn on_opened(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.opened = true;
        self.load_projects(cx);
        let migrated = config::migrate(&self.database);
        if config::remember(&self.database).is_err() || migrated.is_err() {
            warn(window, cx);
        }
        backups::start(self.database.clone(), window, cx);
        self.start_exports(window, cx);
    }

    pub(crate) fn apply_preferences(
        &mut self,
        shown: &Preferences,
        prefs: Preferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let mut next = config::save(&self.database, shown, prefs)?;
        next.library = next.library.for_window();
        let old = std::mem::replace(&mut self.prefs, next);
        if old.app.language != self.prefs.app.language {
            self.prefs.app.language.install();
            self.refresh_language(window, cx);
            cx.refresh_windows();
        }
        if old.library.default_kind != self.prefs.library.default_kind
            && self.editing.is_none()
            && self.editor.pristine(cx)
            && Some(self.editor.kind) == old.library.blank().kind
        {
            self.editor = Editor::new(
                self.prefs.library.blank(),
                &self.editor_settings,
                window,
                cx,
            );
        }
        let current = &self.prefs.app;
        if old.app.theme != current.theme || old.app.font_family != current.font_family {
            crate::theme::install(current, cx);
        }
        if old.app.search_field != current.search_field
            && self.query.term.is_empty()
            && self.search.read(cx).value().is_empty()
            && !self.search.read(cx).is_composing()
        {
            self.query.field = current.search();
            let hint = label(self.query.field.labels().1);
            self.search
                .update(cx, |input, cx| input.set_placeholder(hint, window, cx));
        }
        if old.app.default_sort != current.default_sort {
            self.query.sort = current.sort();
        }
        let resort = old.app.default_sort != current.default_sort;
        let resize = old.app.row_height != current.row_height || old.app.paged != current.paged;
        if old.app.paged != current.paged {
            self.set_paged(current.paged, window, cx);
        }
        if resort {
            self.resort(cx);
        } else if resize {
            self.reload_in_place(cx);
        }
        cx.notify();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_apply_to_new_drafts_and_initial_queries() {
        let mut prefs = Preferences::default();
        assert_eq!(
            prefs.library.blank().kind,
            Some(ReferenceKind::JournalArticle)
        );
        assert_eq!(prefs.app.search(), SearchField::Title);
        prefs.app.search_field = "journal".into();
        prefs.app.default_sort = "year".into();
        prefs.library.default_kind = "book".into();
        assert!(prefs.validate().is_ok());
        assert_eq!(prefs.app.search(), SearchField::Container);
        assert_eq!(prefs.app.sort(), SearchSort::YearDescending);
        assert_eq!(prefs.library.blank().kind, Some(ReferenceKind::Book));
    }
}
