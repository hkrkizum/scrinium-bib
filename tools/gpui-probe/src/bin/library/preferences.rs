//! Apply validated settings without replacing unsaved edits or active queries.
use std::{io, path::Path};

use gpui::{App, Context, Window};
use gpui_kit::component::{Theme, WindowExt as _, notification::Notification};
use reference_application::SearchSort;
use reference_domain::ReferenceKind;

use crate::{
    Draft, Editor, LibraryView, SearchField, backups,
    config::{self, AppConfig, LibraryConfig, Preferences},
    label,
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
        match self.default_sort.as_str() {
            "year" => SearchSort::YearDescending,
            "title" => SearchSort::Title,
            _ => SearchSort::Registration,
        }
    }
}

impl LibraryConfig {
    /// Shelf and view dialogs read their own fresh settings on demand. Do not
    /// keep every manuscript in memory or clone it into each settings draft.
    /// Saving preferences merges the latest on-disk data under the write lock.
    pub(super) fn for_window(mut self) -> Self {
        self.papers.clear();
        self.views.clear();
        self
    }

    pub(super) fn blank(&self) -> Draft {
        Draft {
            kind: ReferenceKind::from_code(&self.default_kind),
            ..Draft::default()
        }
    }
}

fn warn(window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::warning(label("settings-warning")), cx);
}
impl Preferences {
    pub(super) fn read_or_warn(db: &Path, window: &mut Window, cx: &mut App) -> Self {
        let (app, library) = (config::app(), config::library(db));
        if app.is_err() || library.is_err() {
            warn(window, cx);
        }
        Self {
            app: app.unwrap_or_default(),
            library: library.unwrap_or_default().for_window(),
        }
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
        let migrated = config::migrate(&self.database);
        if config::remember(&self.database).is_err() || migrated.is_err() {
            warn(window, cx);
        }
        backups::start(self.database.clone(), window, cx);
    }

    pub(crate) fn apply_preferences(
        &mut self,
        prefs: Preferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let mut next = config::save(&self.database, prefs)?;
        next.library = next.library.for_window();
        let old = std::mem::replace(&mut self.prefs, next);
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
        if old.app.font_family != current.font_family {
            let family = crate::fonts::for_display(&current.font_family, cx);
            Theme::update(cx, |theme| theme.font_family = family);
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
            self.load(0, cx);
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
