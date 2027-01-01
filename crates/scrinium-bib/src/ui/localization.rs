//! Apply locale changes to the live controls without resetting their input.
use super::view::SearchLabels as _;
use crate::ui::{AuthorInputs, Editor, LibraryView, i18n::Language, label};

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

use gpui::{Context, Window};

impl Editor {
    fn localize_inputs(&self, window: &mut Window, cx: &mut Context<LibraryView>) {
        let mut hint = |field: &crate::ui::TextField, key| {
            field.input.update(cx, |input, cx| {
                input.set_placeholder(label(key), window, cx)
            });
        };
        hint(&self.title, "title-hint");
        hint(&self.key, "key-auto");
        for author in &self.authors {
            match &author.inputs {
                Some(AuthorInputs::Person(family, given)) => {
                    hint(family, "family");
                    hint(given, "given");
                }
                Some(AuthorInputs::Group(group)) => hint(group, "organization"),
                None => {}
            }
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
                label(crate::ui::table::jump_hint(self.results.paged)),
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
        if let crate::ui::Panel::Preview(preview) = &self.inspector.panel {
            self.request_detail(preview.id, crate::ui::Intent::Preview);
        }
    }
}
