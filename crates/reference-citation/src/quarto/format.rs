//! Bibliography dialects and key comparison rules for imported and exported records.

/// UTF-8 bibliography formats accepted by Quarto.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Format {
    /// Pandoc's Citation Style Language JSON.
    #[default]
    #[serde(rename = "csl_json")]
    CslJson,
    /// Modern .bib dialect, including ISO publication dates.
    #[serde(rename = "bib_latex")]
    BibLaTex,
    /// Traditional .bib entries for legacy BibTeX tools.
    #[serde(rename = "bib_tex")]
    BibTex,
}

impl Format {
    /// File suffix without a leading dot.
    pub fn extension(self) -> &'static str {
        match self {
            Self::CslJson => "json",
            Self::BibLaTex | Self::BibTex => "bib",
        }
    }

    /// Display name for the selected bibliography dialect.
    pub fn label(self) -> &'static str {
        match self {
            Self::CslJson => "CSL JSON",
            Self::BibLaTex => "BibLaTeX",
            Self::BibTex => "BibTeX",
        }
    }

    pub(super) fn comparable_key(self, key: &str) -> std::borrow::Cow<'_, str> {
        if self == Self::BibTex {
            key.to_ascii_lowercase().into()
        } else {
            key.into()
        }
    }
}

pub(super) fn invalid_bibliography() -> crate::Error {
    crate::Error::Invalid("Invalid or ambiguous existing bibliography".into())
}
