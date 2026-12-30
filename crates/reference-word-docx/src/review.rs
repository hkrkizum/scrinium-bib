//! Prepare a deterministic, library-independent CSL session from verified Word sources.
use crate::model::{Inventory, Rendered, Run};
use reference_citation::{
    Cite, RichText, catalog::Resolved, document, engine::supports_author_suppression,
};
use reference_domain::{Reference, ReferenceId};
use reference_word::{field::Citation, protocol::Work, xml};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// A failed check leaves the input and every other citation mode untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Issue {
    /// The input cannot be resolved to one source per tag.
    #[error("Missing or duplicate source")]
    Source,
    /// Never guess how to migrate unknown snapshot formats.
    #[error("Unknown public snapshot version")]
    Version,
    /// The embedded source and the portable copy disagree.
    #[error("Inconsistent public snapshot")]
    Mismatch,
    /// These Word switches have no equivalent in the current CSL processor.
    #[error("Unsupported suppression")]
    Suppressed,
    /// A single page range cannot safely be attributed to an entire group.
    #[error("Ambiguous grouped locator")]
    GroupPage,
    /// The selected style dropped a requested locator.
    #[error("Style hides pages")]
    HiddenPage,
    /// The style could not produce one result per occurrence.
    #[error("Unable to format the citation sequence")]
    Format,
}

/// Identity of an installed style. No downloaded XML or local path is embedded.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    /// CSL identifier.
    pub id: String,
    /// Effective revision including the parent style.
    pub revision: String,
    /// Locale used for this rendering.
    pub locale: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    style: Revision,
    works: BTreeMap<String, Work>,
}

/// A complete review independent of any installed library.
pub struct Review {
    /// Public records with document-local identifiers.
    pub references: Vec<Reference>,
    /// Last saved style, if this is a Scrinium CSL copy.
    pub previous: Option<Revision>,
    sites: Vec<Citation>,
    group_pages: BTreeMap<usize, Vec<String>>,
    works: BTreeMap<String, Work>,
}

/// A single consistent formatting pass.
pub struct Layout {
    /// Citation and bibliography runs.
    pub rendered: Rendered,
    /// The effective style and locale used for these exact runs.
    pub revision: Revision,
    /// Public data associated with these results.
    pub snapshot: String,
    /// Non-blocking rendering diagnostics by record.
    /// Reference IDs in displayed order, for bibliography diagnostics.
    pub bibliography_ids: Vec<ReferenceId>,
    pub warnings: Vec<reference_citation::Warning>,
}

fn runs(input: RichText) -> Vec<Run> {
    input
        .into_iter()
        .map(|r| Run {
            text: r.text,
            italic: r.italic,
            bold: r.bold,
            superscript: r.superscript,
            subscript: r.subscript,
        })
        .collect()
}

impl Review {
    /// Read after checking document ownership. Never query SQLite or follow URLs.
    pub fn read(doc: &Inventory) -> Result<Self, Issue> {
        let mut sources = HashMap::new();
        for raw in &doc.sources {
            let source = xml::parse_source(raw).map_err(|_| Issue::Source)?;
            if sources.insert(source.tag, raw).is_some() {
                return Err(Issue::Source);
            }
        }
        let mut sites = vec![];
        let mut works = BTreeMap::new();
        for field in &doc.citations {
            let site = Citation::parse(&field.code).map_err(|_| Issue::Source)?;
            if site.tags != field.tags {
                return Err(Issue::Source);
            }
            for tag in &site.tags {
                if !works.contains_key(tag) {
                    let work = xml::work(sources.get(tag).ok_or(Issue::Source)?)
                        .map_err(|_| Issue::Source)?;
                    works.insert(tag.clone(), work);
                }
            }
            sites.push(site);
        }
        if sites.is_empty() {
            return Err(Issue::Source);
        }
        let previous = if let Some(payload) = &doc.state {
            let saved: Snapshot = serde_json::from_str(payload).map_err(|_| Issue::Mismatch)?;
            if saved.version != 1 {
                return Err(Issue::Version);
            }
            for field in &doc.citations {
                for tag in &field.tags {
                    match saved.works.get(tag) {
                        Some(w) if Some(w) != works.get(tag) => return Err(Issue::Mismatch),
                        None if field.locked => return Err(Issue::Mismatch),
                        _ => {}
                    }
                }
            }
            Some(saved.style)
        } else {
            None
        };
        // Library row IDs can collide across documents. Never reuse them as CSL IDs.
        let references = works
            .values()
            .enumerate()
            .map(|(i, work)| {
                work.reference(ReferenceId(i as i64 + 1))
                    .map_err(|_| Issue::Source)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            references,
            previous,
            group_pages: doc.group_pages.clone(),
            sites,
            works,
        })
    }

    /// Format every occurrence in a single pass. Changes to document order also
    /// change numbering, disambiguation and the order of bibliography entries.
    pub fn render(&self, style: &Resolved, locale: &str) -> Result<Layout, Issue> {
        let ids = self
            .works
            .keys()
            .zip(&self.references)
            .map(|(k, r)| (k, r.id))
            .collect::<HashMap<_, _>>();
        let mut sites = Vec::with_capacity(self.sites.len());
        // DOCX is an immutable snapshot; its positions are local to this review.
        for (position, site) in self.sites.iter().enumerate() {
            let opts = &site.options;
            if opts.suppress_year
                || opts.suppress_title
                || (opts.suppress_author
                    && !supports_author_suppression(&style.xml, site.tags.len()))
            {
                return Err(Issue::Suppressed);
            }
            let page = (!opts.page.is_empty()).then(|| opts.page.clone());
            if site.tags.len() > 1 && page.is_some() {
                return Err(Issue::GroupPage);
            }
            let pages = self.group_pages.get(&position);
            if pages.is_some_and(|p| p.len() != site.tags.len() || p.is_empty() || page.is_some()) {
                return Err(Issue::GroupPage);
            }
            let group = site
                .tags
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    Ok(Cite {
                        id: *ids.get(t).ok_or(Issue::Source)?,
                        page: pages.map(|p| p[i].clone()).or_else(|| page.clone()),
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            sites.push(document::Site {
                id: position as u64 + 1,
                items: group,
                suppress_author: opts.suppress_author,
                prefix: opts.prefix.clone(),
                suffix: opts.suffix.clone(),
            });
        }
        let result = document::render(&style.xml, locale, &self.references, &sites).map_err(
            |err| match err {
                document::Error::HiddenPage => Issue::HiddenPage,
                document::Error::InvalidSite | document::Error::Format(_) => Issue::Format,
            },
        )?;
        if result.bibliography.len() != self.references.len() {
            return Err(Issue::Format);
        }
        let (bibliography_ids, bibliography) = result
            .bibliography
            .into_iter()
            .map(|(id, text)| (id, runs(text)))
            .unzip();
        let rendered = Rendered {
            citations: result
                .citations
                .into_iter()
                .map(|(_, text)| runs(text))
                .collect(),
            bibliography,
        };
        let revision = Revision {
            id: style.info.id.clone(),
            revision: style.revision.clone(),
            locale: locale.into(),
        };
        let snapshot = serde_json::to_string(&Snapshot {
            version: 1,
            style: revision.clone(),
            works: self.works.clone(),
        })
        .map_err(|_| Issue::Format)?;
        Ok(Layout {
            revision,
            rendered,
            snapshot,
            bibliography_ids,
            warnings: result.warnings,
        })
    }
}
