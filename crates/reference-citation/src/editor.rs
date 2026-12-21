//! Lossless edits to copies of the built-in CSL templates.

mod patch;
mod template;

use crate::editor::template::Template;
use crate::{Error, Result, catalog, validation};
use roxmltree::Node;

/// Settings for one citation or bibliography layout.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    /// Text before the citation group or bibliography entry.
    pub prefix: String,
    /// Text after the citation group or bibliography entry.
    pub suffix: String,
    /// Separator between citations or the main parts of a reference.
    pub delimiter: String,
    /// Raise this layout above the baseline.
    pub superscript: bool,
    /// Whether this layout prints author names.
    pub authors: bool,
    /// Minimum number of authors for abbreviation. Zero disables abbreviation.
    pub et_al_min: u32,
    /// Number to keep when abbreviating. Zero when abbreviation is disabled.
    pub et_al_use_first: u32,
}

/// Supported properties of one independent style.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// In-text citation settings.
    pub citation: Layout,
    /// Reference list settings.
    pub bibliography: Layout,
    /// Use the short title for journal articles.
    pub journal_short: bool,
    /// Retain DOI output where defined. None if unsupported.
    pub doi: Option<bool>,
    /// Retain URL output where defined. None if unsupported.
    pub url: Option<bool>,
    /// CSL page-range-format or an empty string for the processor default.
    pub page_range: String,
}

/// Inspect one supported template or its personal copy.
pub fn inspect(xml: &str) -> Result<Options> {
    let doc = validation::document(xml)?;
    let (_, options) = checked(doc.root_element())?;
    Ok(options)
}

/// Apply edits to a personal copy while retaining its original XML metadata.
pub fn apply(xml: &str, options: &Options) -> Result<String> {
    let doc = validation::document(xml)?;
    let root = doc.root_element();
    let (template, current) = checked(root)?;
    let info = personal_metadata(root)?;
    options.check(&current)?;
    if options == &current {
        return Ok(xml.into());
    }
    // The original metadata, comments, language override and XML declaration
    // never pass through a serializer. The matching body is patched from the
    // immutable template, so removing an override restores its exact bytes.
    let mut changes = patch::Changes::default();
    changes.page_range(root, template.root()?, &options.page_range);
    changes.replace(info.range().end..root.range().end, template.body(options)?);
    let output = changes.finish(xml)?;
    validation::validate(&output)?;
    Ok(output)
}

fn unsupported() -> Error {
    Error::Invalid("Unsupported or modified CSL template".into())
}

fn metadata<'a, 'i>(root: Node<'a, 'i>) -> Result<Node<'a, 'i>> {
    root.first_element_child()
        .filter(|n| n.has_tag_name("info"))
        .ok_or_else(unsupported)
}

fn personal_metadata<'a, 'i>(root: Node<'a, 'i>) -> Result<Node<'a, 'i>> {
    let info = metadata(root)?;
    let id = info
        .children()
        .find(|n| n.has_tag_name("id"))
        .and_then(|n| n.text())
        .ok_or_else(unsupported)?;
    if !catalog::is_personal_id(id) {
        return Err(Error::Invalid("Edit a personal copy of this style".into()));
    }
    Ok(info)
}

/// Return the verified APA formatting section. Custom type layouts change
/// the meaning of bibliography dates and must never be stripped for this check.
pub(crate) fn personal_apa_body(xml: &str) -> Option<std::ops::Range<usize>> {
    let doc = validation::document(xml).ok()?;
    let root = doc.root_element();
    let info = personal_metadata(root).ok()?;
    let (template, _) = checked(root).ok()?;
    (template == Template::Apa).then(|| info.range().end..root.range().end)
}

// Neither an id nor a template link proves compatibility. Reconstruct all
// formatting instructions from a known template and compare them verbatim.
fn checked(root: Node<'_, '_>) -> Result<(Template, Options)> {
    let template = Template::identify(root)?;
    let options = template.read(root)?;
    options.check(&template.read(template.root()?)?)?;
    let xml = root.document().input_text();
    let body = &xml[metadata(root)?.range().end..root.range().end];
    if body != template.body(&options)? {
        return Err(unsupported());
    }
    Ok((template, options))
}

impl Options {
    fn check(&self, model: &Options) -> Result<()> {
        for (layout, supported) in [
            (&self.citation, model.citation.authors),
            (&self.bibliography, model.bibliography.authors),
        ] {
            for value in [&layout.prefix, &layout.suffix, &layout.delimiter] {
                if value.chars().count() > 64 || value.chars().any(char::is_control) {
                    return Err(Error::Invalid("Invalid CSL punctuation".into()));
                }
            }
            let min = layout.et_al_min;
            let first = layout.et_al_use_first;
            if layout.authors != supported
                || ((min, first) != (0, 0)
                    && (!supported || !(2..=9999).contains(&min) || !(1..min).contains(&first)))
            {
                return Err(Error::Invalid("Invalid author limits".into()));
            }
        }
        if self.doi.is_some() != model.doi.is_some()
            || self.url.is_some() != model.url.is_some()
            || !matches!(
                self.page_range.as_str(),
                "" | "expanded" | "minimal" | "minimal-two" | "chicago-15" | "chicago-16"
            )
        {
            return Err(unsupported());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::personal_apa_body;
    use crate::{
        catalog::Catalog,
        layout::{self, Layouts, Slot},
    };

    #[test]
    fn apa_suffixes_require_a_verified_personal_template() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let catalog = Catalog::open(dir.path())?;
        let apa = catalog.draft("http://www.zotero.org/styles/apa", "Local APA")?;
        assert!(personal_apa_body(&apa.xml).is_some());
        let foreign = apa.xml.replace(&apa.info.id, "urn:foreign:style");
        assert!(personal_apa_body(&foreign).is_none());
        let unrelated = catalog.draft("http://www.zotero.org/styles/nature", "Local numeric")?;
        assert!(personal_apa_body(&unrelated.xml).is_none());
        let altered = apa.xml.replace(
            r#"disambiguate-add-year-suffix="true""#,
            r#"disambiguate-add-year-suffix="false""#,
        );
        assert!(personal_apa_body(&altered).is_none());
        let layouts = Layouts::from([(
            "article-journal".into(),
            vec![Slot {
                field: "title".into(),
                ..Slot::default()
            }],
        )]);
        let custom = layout::apply(&apa.xml, &layouts)?;
        assert!(personal_apa_body(&custom).is_none());
        Ok(())
    }
}
