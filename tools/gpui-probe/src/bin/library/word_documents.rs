//! Read-only document review shared by the desktop panel and synthetic E2E.
use crate::{styles::catalog_dir, word_panel::label};
use reference_citation::{
    catalog::Catalog,
    quarto::{self, Export, Format},
};
use reference_word_docx::{
    Document, Error, Run,
    review::{Issue, Layout, Review},
};
use std::path::Path;

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Output {
    Csl,
    Submission,
    EndNote,
    BibTex,
}

pub(crate) struct Preview {
    pub(crate) before: String,
    pub(crate) after: String,
    pub(crate) report: String,
    pub(crate) counts: (usize, usize),
    pub(crate) allowed: Vec<Output>,
    doc: Document,
    layout: Option<Layout>,
    recovery: Option<Export>,
}

fn message(error: Error) -> &'static str {
    label(match error {
        Error::Invalid => "invalid-doc",
        Error::Io => "io",
        Error::Unsupported => "unsupported",
        Error::Foreign => "foreign",
        Error::Unresolved => "unresolved",
        Error::Edited => "edited",
        Error::TooLarge => "too-large",
        Error::Destination => "save-path-error",
        Error::Changed => "changed",
    })
}

fn issue(error: Issue) -> &'static str {
    label(match error {
        Issue::Source => "unresolved",
        Issue::Version => "version",
        Issue::Mismatch => "mismatch",
        Issue::Suppressed => "suppress",
        Issue::GroupPage => "group-page",
        Issue::HiddenPage => "hidden-page",
        Issue::Format => "format-error",
    })
}

/// Keep the library's preferred style first. Unknown style IDs never become paths.
pub(crate) fn styles(preferred: &str) -> Result<Vec<(String, String)>> {
    let catalog = Catalog::open(catalog_dir()).map_err(|_| label("catalog"))?;
    let mut styles = catalog
        .styles()
        .iter()
        .map(|s| (s.id.clone(), s.title.clone()))
        .collect::<Vec<_>>();
    styles.sort_by_key(|(id, _)| id != preferred);
    Ok(styles)
}

fn comparison(sites: impl Iterator<Item = String>, bibliography: String) -> String {
    let mut lines = sites
        .enumerate()
        .map(|(i, text)| format!("{}.  {text}", i + 1))
        .collect::<Vec<_>>();
    if !bibliography.is_empty() {
        lines.push(format!("\n{}\n{}", label("bib-heading"), bibliography));
    }
    lines.join("\n")
}

fn plain(runs: &[Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect()
}

/// Resolve every occurrence from the closed file without reading the local library.
pub(crate) fn inspect(path: &Path, style: &str, locale: &str) -> Result<Preview> {
    let doc = Document::open(path).map_err(message)?;
    doc.verify().map_err(message)?;
    let info = doc.inventory();
    let review = Review::read(info).map_err(issue)?;
    let counts = (info.citations.len(), review.references.len());
    let before = comparison(
        info.citations.iter().map(|c| c.text.clone()),
        info.bibliography
            .as_ref()
            .map(|b| b.text.clone())
            .unwrap_or_default(),
    );
    let mut report = Vec::new();
    let mut allowed = Vec::new();
    if let Some(previous) = &review.previous {
        report.push(label("snapshot").to_string());
        if previous.id != style || previous.locale != locale {
            report.push(label("rev-changed").into());
        }
    } else {
        report.push(label("native").to_string());
        allowed.push(Output::EndNote);
    }
    if info.bibliography.is_none() {
        report.push(label("bib-missing").into());
    }
    if info.citations.iter().all(|c| !c.text.trim().is_empty())
        && info
            .bibliography
            .as_ref()
            .is_none_or(|b| !b.text.trim().is_empty())
    {
        allowed.push(Output::Submission);
    }
    let layout = Catalog::open(catalog_dir())
        .and_then(|c| c.resolve(style))
        .map_err(|_| Issue::Format)
        .and_then(|resolved| {
            if review.previous.as_ref().is_some_and(|p| {
                p.id == style && p.locale == locale && p.revision != resolved.revision
            }) {
                report.push(label("rev-changed").into());
            }
            review.render(&resolved, locale)
        });
    let (layout, after) = match layout {
        Ok(layout) => {
            let r = &layout.rendered;
            let after = comparison(
                r.citations.iter().map(|runs| plain(runs)),
                r.bibliography
                    .iter()
                    .map(|runs| plain(runs))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
            if !layout.warnings.is_empty() {
                report.push(format!("{} ({})", label("warnings"), layout.warnings.len()));
            }
            allowed.push(Output::Csl);
            (Some(layout), after)
        }
        Err(e) => (None, issue(e).to_string()),
    };
    let recovery = quarto::prepare_as(&review.references, Format::BibTex)
        .ok()
        .filter(|e| e.errors().is_empty());
    if recovery.is_some() {
        allowed.push(Output::BibTex);
    } else {
        report.push(label("bib-error").into());
    }
    Ok(Preview {
        doc,
        before,
        after,
        report: report.join("\n"),
        counts,
        allowed,
        layout,
        recovery,
    })
}

impl Preview {
    /// Publish the reviewed snapshot, never the active library or live Word selection.
    pub(crate) fn save(&self, kind: Output, destination: &Path) -> Result<()> {
        if !self.allowed.contains(&kind) {
            return Err(label("unsupported"));
        }
        match kind {
            Output::Csl => {
                let layout = self.layout.as_ref().ok_or(label("format-error"))?;
                self.doc
                    .csl_copy(destination, &layout.rendered, &layout.snapshot)
            }
            Output::Submission => self.doc.submission_copy(destination),
            Output::EndNote => self.doc.handoff_copy(destination),
            Output::BibTex => {
                self.doc.check_current().map_err(message)?;
                return self
                    .recovery
                    .as_ref()
                    .ok_or(label("bib-error"))?
                    .save(destination)
                    .map_err(|_| label("save-path-error"));
            }
        }
        .map_err(message)
    }
}

/// Exercise the same save gates without a display or Office installation.
#[cfg(debug_assertions)]
pub(crate) fn exercise(path: &Path, dir: &Path) -> Result<()> {
    let style = "http://www.zotero.org/styles/nlm-citation-sequence";
    let native = inspect(path, style, "en-US")?;
    let csl = dir.join("csl.docx");
    native.save(Output::Csl, &csl)?;
    let reread = inspect(&csl, style, "en-US")?;
    if reread.allowed.contains(&Output::EndNote)
        || reread.counts != native.counts
        || reread.after != native.after
    {
        return Err(label("mismatch"));
    }
    reread.save(Output::Submission, &dir.join("submission.docx"))?;
    reread.save(Output::BibTex, &dir.join("recovered.bib"))?;
    native.save(Output::EndNote, &dir.join("endnote.docx"))?;
    Ok(())
}
