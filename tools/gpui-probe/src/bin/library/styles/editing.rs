//! Preview and commit a new personal style revision as one transaction.

use super::{
    contract::{Action, Manager},
    editor::Draft,
    files,
    text::label,
};
use gpui::{App, AppContext as _, Context, PromptButton, PromptLevel, Window};
use reference_citation::{
    Error, Result,
    catalog::{Catalog, ImportPlan, is_personal_id},
    editor::{self, Options},
    layout::{self, Layouts},
};

type Values = (Options, Layouts);

#[derive(Clone)]
pub(super) struct Session {
    base: String,
    initial: Values,
    compared: Option<Values>,
    pub(super) title: String,
}

impl Session {
    fn open(catalog: &Catalog, id: &str) -> Result<Self> {
        let draft = if is_personal_id(id) {
            catalog.resolve(id)?
        } else {
            let source = catalog
                .get(id)
                .ok_or_else(|| Error::Invalid("Missing source style".into()))?;
            let prefix = source
                .title
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(90)
                .collect::<String>();
            let name = (1..=catalog.styles().len() + 1)
                .map(|n| format!("{prefix} ({} {n})", label("style-edition")))
                .find(|candidate| {
                    !catalog
                        .styles()
                        .iter()
                        .any(|style| style.title.eq_ignore_ascii_case(candidate))
                })
                .ok_or_else(|| Error::Invalid("No available personal title".into()))?;
            catalog.draft(id, &name)?
        };
        let (base, layouts) = layout::split(&draft.xml)?;
        let initial = (editor::inspect(&base)?, layouts);
        Ok(Self {
            base,
            initial,
            compared: None,
            title: draft.info.title,
        })
    }

    fn plan(&self, catalog: &Catalog, values: &Values) -> Result<(ImportPlan, String)> {
        let xml = layout::apply(&editor::apply(&self.base, &values.0)?, &values.1)?;
        let plan = catalog.stage_edit(&xml)?;
        let id = plan
            .changes
            .first()
            .ok_or_else(|| Error::Invalid("Unchanged style".into()))?
            .next
            .id
            .clone();
        Ok((plan, id))
    }
}

impl Manager {
    pub(super) fn start_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(catalog) = self.catalog.clone() else {
            return;
        };
        if self.plan.is_some() || self.editor.is_some() {
            return;
        }
        self.busy = true;
        self.runtime.generation += 1;
        let selected = self.selected.clone();
        let job = cx.background_spawn(async move { Session::open(&catalog, &selected) });
        cx.spawn_in(window, async move |view, cx| {
            let result = job.await;
            // A closed window cannot consume this draft.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                cx.notify();
                let Ok(session) = result else {
                    this.status = label("style-readonly").into();
                    return;
                };
                let (options, layouts) = session.initial.clone();
                this.comparison = this.preview.take();
                this.editor = Some(Draft::new(options, layouts, window, cx));
                this.edit = Some(session);
                this.review = 0;
            });
        })
        .detach();
    }

    pub(super) fn compare(&mut self, cx: &mut Context<Self>) {
        let (Some(draft), Some(mut session), Some(catalog)) =
            (&self.editor, self.edit.clone(), self.catalog.clone())
        else {
            return;
        };
        let values = match draft.values(cx) {
            Ok(values) => values,
            Err(message) => {
                self.status = message;
                return;
            }
        };
        self.busy = true;
        self.preview = None;
        self.plan = None;
        session.compared = None;
        let job = cx.background_spawn(async move {
            let result = session.plan(&catalog, &values).and_then(|(plan, _)| {
                files::trial(&plan)?;
                Ok(plan)
            });
            (session, result, values)
        });
        cx.spawn(async move |view, cx| {
            let (mut session, result, values) = job.await;
            // Drop the comparison if its owner has closed.
            let _ = view.update(cx, move |this, cx| {
                this.busy = false;
                match result {
                    Ok(plan) => {
                        session.compared = Some(values);
                        this.plan = Some(plan);
                        this.refresh(cx);
                    }
                    Err(error) => {
                        this.status = super::editor::example_error(error);
                        if this.comparison.is_none() {
                            this.refresh(cx);
                        }
                    }
                }
                this.edit = Some(session);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn ready_to_save(&self, cx: &App) -> bool {
        !self.busy
            && self.plan.is_some()
            && self.preview.is_some()
            && self.comparison.is_some()
            && self
                .edit
                .as_ref()
                .and_then(|s| s.compared.as_ref())
                .is_some_and(|compared| {
                    self.editor
                        .as_ref()
                        .and_then(|d| d.values(cx).ok())
                        .as_ref()
                        == Some(compared)
                })
    }

    pub(super) fn finish_edit(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_none() {
            return;
        }
        if save {
            if self.ready_to_save(cx) {
                self.files(Action::Confirm, window, cx);
            }
            return;
        }
        if let (Some(draft), Some(session)) = (&self.editor, &self.edit)
            && draft.changed()
        {
            let answer = window.prompt(
                PromptLevel::Warning,
                label("style-unsaved"),
                Some(&session.title),
                &[
                    PromptButton::cancel(label("cancel")),
                    PromptButton::new(label("paper-discard")),
                ],
                cx,
            );
            self.busy = true;
            cx.spawn_in(window, async move |view, cx| {
                let discard = matches!(answer.await, Ok(1));
                // A closed manager has no editor left to dismiss.
                let _ = view.update_in(cx, |this, _, cx| {
                    this.busy = false;
                    if discard {
                        this.discard_edit(cx);
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        self.discard_edit(cx);
    }

    fn discard_edit(&mut self, cx: &mut Context<Self>) {
        self.editor = None;
        self.edit = None;
        self.plan = None;
        self.refresh(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_citation::{catalog::Catalog, layout::Slot};
    const NLM: &str = "http://www.zotero.org/styles/nlm-citation-sequence";

    #[test]
    fn cancel_compare_save_and_reopen_preserve_original() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut catalog = Catalog::open(root.path())?;
        let original = catalog.resolve(NLM)?;
        let count = catalog.styles().len();
        let edit = Session::open(&catalog, NLM)?;
        let mut values = edit.initial.clone();
        values.0.citation.prefix = "[".into();
        values.0.citation.suffix = "]".into();
        values.1.insert(
            "article-journal".into(),
            vec![Slot {
                field: "title".into(),
                prefix: "".into(),
                suffix: "!".into(),
            }],
        );
        let (plan, id) = edit.plan(&catalog, &values)?;
        assert_eq!(Catalog::open(root.path())?.styles().len(), count);
        let altered = plan.resolve(&id)?;
        assert_ne!(altered.xml, original.xml);
        let sample = super::super::model::samples(Some(0))?;
        let formatted = super::super::model::format(&altered.xml, "", &sample, &[])?;
        assert_eq!(
            reference_citation::output::Document::new(&formatted.citations, false)?.plain,
            "[1]"
        );
        catalog.apply(plan, true)?;
        let reopened = Session::open(&catalog, &id)?;
        assert_eq!(reopened.initial, values);
        let mut other = values;
        other.0.citation.prefix = "(".into();
        let (plan, same) = reopened.plan(&catalog, &other)?;
        assert_eq!(id, same);
        catalog.apply(plan, true)?;
        assert_eq!(catalog.history(&id)?.len(), 1);
        assert_eq!(catalog.resolve(NLM)?.xml, original.xml);
        Ok(())
    }

    #[test]
    fn custom_macros_are_read_only_and_create_no_copies() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut catalog = Catalog::open(root.path())?;
        let style = catalog.draft(NLM, "Unknown template")?;
        let custom = style.xml.replace(
            "<macro name=\"bibliography\">",
            "<macro name=\"bibliography\"><text value=\"extra\"/>",
        );
        let plan = catalog.stage_edit(&custom)?;
        catalog.apply(plan, true)?;
        assert!(Session::open(&catalog, &style.info.id).is_err());
        assert_eq!(catalog.resolve(&style.info.id)?.xml, custom);
        Ok(())
    }
}
