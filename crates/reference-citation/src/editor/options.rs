//! Editable template settings and their constraints.
use crate::{Error, Result};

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

pub(super) fn unsupported() -> Error {
    Error::Invalid("Unsupported or modified CSL template".into())
}

impl Options {
    pub(super) fn check(&self, model: &Options) -> Result<()> {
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
