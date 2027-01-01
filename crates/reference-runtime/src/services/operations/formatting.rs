//! Style selection, rendering, and publication without a window.
/// Personal stylesheet staging.
pub mod editing;
/// Library-local citation lists.
pub mod paper;
/// Checks on the full bibliography before a view truncates the output.
pub mod preflight;
/// Quarto publication workflows.
pub mod quarto;
/// Compare a guideline example with installed styles.
pub mod recommend;
/// Distribution resource verification.
pub mod smoke;
#[cfg(test)]
mod tests;

use super::{
    journals,
    styles::{Output, model},
};
use crate::{
    config,
    services::{batch, papers::Sites, publishing::Outcome, research},
};
use reference_citation::{
    Error, Rendered, Result,
    catalog::{Catalog, ImportPlan},
    output::Document,
};
use reference_domain::{Reference, ReferenceId};
use std::path::{Path, PathBuf};

/// The installed catalog for this device.
pub fn catalog_dir() -> PathBuf {
    config::config_dir().join("styles")
}

/// An exact style selection used for detail previews and quick copies.
#[derive(Clone, PartialEq, Eq)]
pub struct Choice {
    /// Human-readable name.
    pub title: String,
    /// Catalog ID.
    pub id: String,
    /// Expected revision, empty for a local trial.
    pub revision: String,
    /// Citation locale.
    pub locale: String,
}

impl Choice {
    /// Resolve a style and optionally persist its exact revision as the library default.
    pub fn select(
        catalog: &Catalog,
        id: &str,
        locale: &str,
        save_in: Option<&Path>,
    ) -> Outcome<Self> {
        let style = catalog.resolve(id).map_err(|_| "styles-missing")?;
        let choice = Choice {
            title: style
                .info
                .title
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(2048)
                .collect::<String>()
                .trim_end()
                .to_owned(),
            id: id.to_owned(),
            revision: style.revision,
            locale: locale.to_owned(),
        };
        if let Some(db) = save_in {
            config::set_default_style(
                db,
                &choice.id,
                &choice.revision,
                &choice.locale,
                &choice.title,
            )
            .map_err(|_| "styles-config")?;
        }
        Ok(choice)
    }

    /// Render saved records into a transferable document, preserving warnings.
    pub fn document(
        &self,
        db: &Path,
        ids: &[ReferenceId],
        which: Output,
    ) -> Outcome<(Document, bool)> {
        let catalog = Catalog::open(catalog_dir()).map_err(|_| "styles-catalog")?;
        let rendered = render_selection(&catalog, db, ids, self)?;
        Ok((
            model::document(&rendered, which).map_err(|_| "styles-failed")?,
            !rendered.warnings.is_empty(),
        ))
    }

    /// Return installed alternatives even when the selected style is no longer usable.
    pub fn detail(&self, db: &Path, id: ReferenceId) -> Outcome<Detail> {
        let catalog = Catalog::open(catalog_dir()).map_err(|_| "styles-catalog")?;
        let rendered = render_selection(&catalog, db, &[id], self);
        let styles = catalog
            .styles()
            .iter()
            .map(|s| (s.id.clone(), s.title.clone()))
            .collect();
        Ok(Detail { styles, rendered })
    }
}

/// Style choices and the corresponding preview of one reference.
pub struct Detail {
    /// Installed IDs and titles.
    pub styles: Vec<(String, String)>,
    /// Current output or the error specific to the trial.
    pub rendered: Outcome<Rendered>,
}

/// Resolve and pin the style before reading the selected records.
pub fn render_selection(
    catalog: &Catalog,
    db: &Path,
    ids: &[ReferenceId],
    choice: &Choice,
) -> Outcome<Rendered> {
    let style =
        model::pinned(catalog, &choice.id, &choice.revision).map_err(|_| "styles-missing")?;
    let mut works = research::records(db, ids).map_err(|_| "styles-pick")?;
    let notes = journals::apply(&mut works).map_err(|_| "styles-failed")?;
    let mut rendered =
        model::format(&style.xml, &choice.locale, &works, &[]).map_err(|_| "styles-failed")?;
    rendered.warnings.extend(notes);
    Ok(rendered)
}

/// Inputs that can be loaded independently when a manuscript is refreshed.
pub struct Inputs {
    /// References and batch membership verified in the current library.
    pub works: Outcome<Vec<Reference>>,
    /// Installed styles independent of the selection.
    pub catalog: Result<Catalog>,
    /// User favorites and default style, if settings were readable.
    pub preferences: Option<(Vec<String>, String, String)>,
    /// Recently used styles.
    pub recent: Vec<String>,
}

/// Read an explicit selection, a live batch, or synthetic examples.
pub fn load(db: &Path, ids: &[ReferenceId], batch: Option<&batch::Source>) -> Inputs {
    let works = if let Some(source) = batch {
        source.load(db, ids)
    } else if ids.is_empty() {
        model::samples(None).map_err(|_| "styles-pick")
    } else {
        research::records(db, ids).map_err(|_| "styles-pick")
    };
    let catalog = Catalog::open(catalog_dir());
    let preferences = config::app()
        .ok()
        .zip(config::library(db).ok())
        .map(|(app, library)| {
            (
                app.style_favorites,
                library.style_id,
                library.style_revision,
            )
        });
    Inputs {
        works,
        catalog,
        preferences,
        recent: config::recent_styles(),
    }
}

/// One immutable primary preview and an optional, independently fallible comparison.
pub struct Preview {
    /// Primary output including preflight warnings.
    pub primary: Rendered,
    /// Comparison rendering or its own failure.
    pub other: Option<Result<Rendered>>,
    /// The selected style no longer matches the expected revision.
    pub changed: bool,
    /// Revision used to produce the primary output.
    pub revision: String,
}

/// Snapshot of the citation set and style choices to compare.
pub struct Request {
    /// Catalog available when the caller requested rendering.
    pub catalog: Catalog,
    /// Staged styles that have not been installed yet.
    pub plan: Option<ImportPlan>,
    /// Index of the staged style under review.
    pub review: usize,
    /// Compare an edit with its base style.
    pub editing: bool,
    /// Selected installed style.
    pub id: String,
    /// Optional comparison style.
    pub pinned: Option<String>,
    /// Language for both renderings.
    pub locale: String,
    /// Citation occurrences in reading order.
    pub works: Vec<Reference>,
    /// Page locators per occurrence.
    pub pages: Vec<String>,
    /// Cluster boundaries.
    pub sites: Sites,
    /// Expected default revision, if any.
    pub revision: Option<String>,
}

impl Request {
    /// Resolve both styles and render the same input. A synthetic example
    /// replaces all real occurrences and deliberately skips journal policy.
    pub fn run(self, example: Option<Reference>) -> Result<Preview> {
        let Self {
            catalog,
            plan,
            review,
            editing,
            id,
            pinned,
            locale,
            mut works,
            mut pages,
            mut sites,
            revision,
        } = self;
        let (current, other) = if let Some(plan) = plan {
            let change = plan
                .changes
                .get(review)
                .ok_or_else(|| Error::Invalid("Missing candidate".into()))?;
            (
                plan.resolve(&change.next.id)?,
                if editing {
                    Some(id.clone())
                } else {
                    change.previous.as_ref().map(|old| old.id.clone())
                },
            )
        } else {
            (
                catalog.resolve(&id)?,
                pinned.filter(|p| !editing && *p != id),
            )
        };
        let changed = revision.is_some_and(|r| r != current.revision && current.info.id == id);
        let notes = if let Some(sample) = example {
            works = vec![sample];
            sites.clear();
            pages.clear();
            Vec::new()
        } else {
            journals::apply(&mut works)?
        };
        let render = |xml: &str| -> Result<Rendered> {
            let mut result = model::format_sites(xml, &locale, &works, &pages, &sites)?;
            result.warnings.extend(notes.iter().cloned());
            preflight::prepare(&mut result, &works);
            Ok(result)
        };
        let primary = render(&current.xml)?;
        let other = other.map(|id| render(&catalog.resolve(&id)?.xml));
        Ok(Preview {
            primary,
            other,
            changed,
            revision: current.revision,
        })
    }
}

/// Bind only after confirming that the original batch can be read.
pub fn bind_batch(
    db: &Path,
    mut source: batch::Source,
) -> Outcome<(Vec<ReferenceId>, batch::Source)> {
    let ids = source
        .target
        .read(db, &source.query, source.scope.as_ref(), batch::LIMIT)?;
    source.target.bind(db)?;
    Ok((ids, source))
}
