//! Shared formatting boundary for editors with independently addressable ranges.
//! Hosts resolve library identities before calling this module. It never edits a file.
use crate::{Cite, RichText, Run, Warning, engine};
use reference_domain::{Reference, ReferenceId, citation_sites};

/// One occurrence in document order. The host assigns a unique, nonzero
/// range ID; moving the range does not change the works it references.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    /// Document-local range ID, independent of citation numbers.
    pub id: u64,
    /// One or more document-local references and their locators.
    pub items: Vec<Cite>,
    /// Omit the author on this single-work APA citation only.
    pub suppress_author: bool,
    /// Literal text preceding the entire formatted group.
    pub prefix: String,
    /// Literal text following the entire formatted group.
    pub suffix: String,
}

/// One complete rendering, with explicit destinations for both kinds of output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Range ID and formatted group, in document order.
    pub citations: Vec<(u64, RichText)>,
    /// Only cited records, paired with their resolved IDs in CSL order.
    pub bibliography: Vec<(ReferenceId, RichText)>,
    /// Non-blocking metadata diagnostics.
    pub warnings: Vec<Warning>,
    /// Indent continuation lines of each entry when supported by the host.
    pub hanging_indent: bool,
}

/// Failures prevent the host from applying a partial result.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Ambiguous destination or invalid citation group.
    #[error("Invalid document citation site")]
    InvalidSite,
    /// A requested locator would be lost in this style.
    #[error("Style hides a cited page")]
    HiddenPage,
    /// A reference could not be resolved or the CSL session failed.
    #[error(transparent)]
    Format(#[from] crate::Error),
}

/// Resolve the complete document at once so sorting, disambiguation and
/// repeated citations all use the same CSL session. The input order is the
/// order of ranges in the text, never a sort by IDs or by author.
pub fn render(
    style: &str,
    locale: &str,
    sources: &[Reference],
    sites: &[Site],
) -> Result<Layout, Error> {
    if sites.is_empty() {
        return Err(Error::InvalidSite);
    }
    let plan = citation_sites::plan(
        sites.iter().map(|site| (site.id, site.items.clone())),
        |item| item.id,
    )
    .ok_or(Error::InvalidSite)?;
    let suppress_author: Vec<_> = sites.iter().map(|site| site.suppress_author).collect();
    let engine::Checked::Complete(result) =
        engine::render_sites(style, locale, sources, &plan.groups, &suppress_author)?
    else {
        return Err(Error::HiddenPage);
    };
    // CSL may sort the entries but must still emit one per distinct work.
    if result.bibliography_ids.len() != plan.first_use.len() {
        return Err(Error::InvalidSite);
    }
    let citations = sites
        .iter()
        .zip(result.citations)
        .map(|(site, mut text)| {
            if !site.prefix.is_empty() {
                text.insert(
                    0,
                    Run {
                        text: site.prefix.clone(),
                        ..Run::default()
                    },
                );
            }
            if !site.suffix.is_empty() {
                text.push(Run {
                    text: site.suffix.clone(),
                    ..Run::default()
                });
            }
            (site.id, text)
        })
        .collect();
    Ok(Layout {
        citations,
        bibliography: result
            .bibliography_ids
            .into_iter()
            .zip(result.bibliography)
            .collect(),
        warnings: result.warnings,
        hanging_indent: result.hanging_indent,
    })
}
