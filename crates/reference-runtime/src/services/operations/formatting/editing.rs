//! Personal CSL revisions and validation.
use crate::i18n::style_label as label;
use reference_citation::{
    Error, Result,
    catalog::{Catalog, ImportPlan, is_personal_id},
    editor::{self, Options},
    layout::{self, Layouts},
};

/// Options and per-type layouts for the staged style.
pub type Values = (Options, Layouts);

/// Personal style working copy, kept separate from the installed catalog.
#[derive(Clone)]
pub struct Session {
    base: String,
    /// Values at the start of editing.
    pub initial: Values,
    /// Values most recently compared.
    pub compared: Option<Values>,
    /// Title of the personal edition.
    pub title: String,
}

impl Session {
    /// Read a personal style or stage a copy with a unique title.
    pub fn open(catalog: &Catalog, id: &str) -> Result<Self> {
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

    /// Test all affected styles without updating the installed catalog.
    pub fn compare(&self, catalog: &Catalog, values: &Values) -> Result<ImportPlan> {
        let (plan, _) = self.plan(catalog, values)?;
        crate::services::operations::styles::trial(&plan)?;
        Ok(plan)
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
