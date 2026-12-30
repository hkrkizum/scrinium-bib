//! Read-only document review shared by the desktop panel and synthetic E2E.
pub(crate) mod drafts;
#[cfg(debug_assertions)]
pub(crate) mod exercise;
pub(crate) mod reading;
use crate::{styles::catalog_dir, word_panel::label};
use reference_citation::{
    catalog::Catalog,
    quarto::{self, Export, Format},
};
use reference_word_docx::{
    Document, Error, PrivacyField, Run,
    draft::Proof,
    review::{Issue, Layout, Review},
};
use std::path::Path;

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Output {
    Csl,
    Submission,
    Odt,
    WordStandard,
    BibTex,
    Pdf,
}

impl Output {
    /// Filename suffix for a new copy. The original manuscript name comes first.
    pub(crate) fn suffix(self) -> &'static str {
        match self {
            Self::Csl => "csl.docx",
            Self::Submission => "submission.docx",
            Self::Odt => "formatted.odt",
            Self::WordStandard => "word-standard.docx",
            Self::BibTex => "references.bib",
            Self::Pdf => "formatted.pdf",
        }
    }
}

pub(crate) struct Preview {
    pub(crate) reading: Option<reading::Reading>,
    pub(crate) before: String,
    pub(crate) after: String,
    pub(crate) report: String,
    pub(crate) counts: (usize, usize),
    pub(crate) allowed: Vec<Output>,
    doc: Option<Document>,
    original: Option<Proof>,
    draft: bool,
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

fn warning_lines(
    warnings: &[reference_citation::Warning],
    ids: &[reference_domain::ReferenceId],
) -> String {
    let numbers = ids
        .iter()
        .enumerate()
        .map(|(i, id)| (id, i + 1))
        .collect::<std::collections::HashMap<_, _>>();
    let mut lines = vec![format!("{} ({})", label("warnings"), warnings.len())];
    for warning in warnings.iter().take(100) {
        let note = crate::styles::text::warning(&warning.message);
        lines.push(match numbers.get(&warning.id) {
            Some(number) => format!("{} #{number}  {note}", label("bib-heading")),
            None => note,
        });
    }
    if warnings.len() > 100 {
        lines.push("...".into());
    }
    lines.join("\n")
}

// Report only validated tags and occurrence numbers, never the manuscript body.
fn diagnose(info: &reference_word_docx::Inventory, error: Error) -> String {
    use std::collections::HashMap;
    let mut sources = HashMap::new();
    for raw in &info.sources {
        if let Ok(source) = reference_word::xml::parse_source(raw) {
            let status = match &source.managed {
                None => Some("unowned"),
                Some(record) if record.fingerprint != source.fingerprint => Some("changed-source"),
                _ => None,
            };
            sources
                .entry(source.tag.to_ascii_lowercase())
                .and_modify(|s| *s = Some("many-sources"))
                .or_insert(status);
        }
    }
    let mut lines = vec![message(error).into()];
    for (i, site) in info.citations.iter().enumerate() {
        for tag in &site.tags {
            if let Some(key) = sources
                .get(&tag.to_ascii_lowercase())
                .copied()
                .unwrap_or(Some("no-source"))
            {
                lines.push(format!("#{}  {tag}  {}", i + 1, label(key)));
                if lines.len() > 100 {
                    lines.push("...".into());
                    return lines.join("\n");
                }
            }
        }
    }
    lines.join("\n")
}

/// Resolve every occurrence from the closed file without reading the local library.
pub(crate) fn inspect(path: &Path, style: &str, locale: &str) -> Result<Preview> {
    let doc = Document::open(path).map_err(message)?;
    if doc.inventory().citations.is_empty() {
        return Err(label("no-project"));
    }
    prepare(doc, style, locale, None)
}

/// Return the metadata categories found in a source or a published copy.
pub(crate) fn inspect_privacy(path: &Path) -> Result<Option<String>> {
    let document = Document::open(path).map_err(message)?;
    let fields = document.privacy_fields().map_err(message)?;
    document.check_current().map_err(message)?;
    Ok(privacy_notice(&fields))
}

fn privacy_notice(fields: &[PrivacyField]) -> Option<String> {
    if fields.is_empty() {
        return None;
    }
    let names = fields
        .iter()
        .map(|field| {
            label(match field {
                PrivacyField::Creator => "privacy-creator",
                PrivacyField::LastEditor => "privacy-editor",
                PrivacyField::Company => "privacy-company",
                PrivacyField::Manager => "privacy-manager",
                PrivacyField::CustomProperty => "privacy-custom",
                PrivacyField::Thumbnail => "privacy-thumbnail",
            })
        })
        .collect::<Vec<_>>();
    Some(format!("{} {}", label("privacy"), names.join(" / ")))
}

fn prepare(
    doc: Document,
    style: &str,
    locale: &str,
    binding: Option<drafts::Binding>,
) -> Result<Preview> {
    let info = doc.inventory();
    let before = comparison(
        info.citations.iter().map(|c| c.text.clone()),
        info.bibliography
            .as_ref()
            .map(|b| b.text.clone())
            .unwrap_or_default(),
    );
    let mut report = Vec::new();
    if let Some(note) = privacy_notice(&doc.privacy_fields().map_err(message)?) {
        report.push(note);
    }
    if let Err(error) = doc.verify_for_formatting() {
        report.push(message(error).into());
        let after = diagnose(info, error);
        let counts = (
            info.citations.len(),
            info.citations
                .iter()
                .flat_map(|field| &field.tags)
                .collect::<std::collections::HashSet<_>>()
                .len(),
        );
        return Ok(Preview {
            reading: None,
            original: None,
            before,
            after,
            counts,
            report: report.join("\n"),
            allowed: vec![],
            doc: Some(doc),
            draft: false,
            layout: None,
            recovery: None,
        });
    }
    let review = Review::read(info).map_err(issue)?;
    let counts = (info.citations.len(), review.references.len());
    let mut allowed = Vec::new();
    if binding.is_none() {
        if let Some(previous) = &review.previous {
            report.push(label("snapshot").to_string());
            if previous.id != style || previous.locale != locale {
                report.push(label("rev-changed").into());
            }
        } else {
            report.push(label("native").to_string());
            allowed.push(Output::WordStandard);
        }
    }
    if binding.is_none() && info.bibliography.is_none() {
        report.push(label("bib-missing").into());
    }
    if binding.is_none()
        && info.citations.iter().all(|c| !c.text.trim().is_empty())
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
            if binding.is_some() {
                report.push(
                    label(if doc.is_odt() {
                        "odt-info"
                    } else if !info.group_pages.is_empty() {
                        "per-work-pages"
                    } else {
                        "draft-info"
                    })
                    .to_string(),
                );
            }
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
                report.push(warning_lines(&layout.warnings, &layout.bibliography_ids));
            }
            if doc.is_odt() {
                allowed.extend([Output::Odt, Output::Pdf]);
            } else if !info.group_pages.is_empty() {
                allowed.extend([Output::Submission, Output::Pdf]);
            } else {
                allowed.push(Output::Csl);
                if binding.is_some() {
                    allowed.extend([Output::WordStandard, Output::Submission, Output::Pdf]);
                }
            }
            (Some(layout), after)
        }
        Err(e) => (None, issue(e).to_string()),
    };
    let recovery = binding
        .is_none()
        .then(|| {
            let export = quarto::prepare_as(&review.references, Format::BibTex)
                .ok()
                .filter(|e| e.errors().is_empty());
            if export.is_some() {
                allowed.push(Output::BibTex);
            } else {
                report.push(label("bib-error").into());
            }
            export
        })
        .flatten();
    let draft = binding.is_some();
    let doc = if let Some(binding) = binding {
        doc.with_publish_guard(move || binding.check().is_ok())
    } else {
        doc
    };
    Ok(Preview {
        reading: None,
        original: None,
        doc: Some(doc),
        draft,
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
    /// Effective CSL selection used for the displayed draft.
    pub(crate) fn revision(&self) -> Option<&reference_word_docx::review::Revision> {
        self.layout.as_ref().map(|layout| &layout.revision)
    }

    /// Compare the file with the exact bytes read for this preview.
    pub(crate) fn source_current(&self) -> bool {
        if let Some(doc) = &self.doc {
            return doc.check_current().is_ok();
        }
        self.original
            .as_ref()
            .is_some_and(|proof| proof.check_current().is_ok())
    }

    /// A proof of literal draft markers must never be offered as a PDF.
    pub(crate) fn unformatted(&self) -> bool {
        self.original.is_some()
    }

    fn snapshot(&self) -> Result<Vec<u8>> {
        if !self.allowed.contains(&Output::Pdf) {
            return Err(label("page-unavailable"));
        }
        let doc = self.doc.as_ref().ok_or(label("unsupported"))?;
        let layout = self.layout.as_ref().ok_or(label("format-error"))?;
        doc.submission_bytes(&layout.rendered).map_err(message)
    }

    pub(crate) fn book(&self) -> Result<crate::word_pages::Book> {
        let bytes = match &self.original {
            Some(draft) => draft.read().map_err(message)?,
            None => self.snapshot()?,
        };
        Ok(crate::word_pages::Book::new(bytes))
    }

    fn save_pdf(&self, doc: &Document, dest: &Path) -> Result<()> {
        use std::io::Write;
        let path_error = label("save-path-error");
        let parent = dest.parent().ok_or(path_error)?;
        if !dest
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
            || dest.try_exists().map_err(|_| path_error)?
        {
            return Err(path_error);
        }
        let pdf = crate::word_pages::pdf(self.snapshot()?).map_err(|_| label("pdf-error"))?;
        let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| path_error)?;
        temp.write_all(&pdf)
            .and_then(|()| temp.as_file().sync_all())
            .map_err(|_| label("io"))?;
        doc.check_publication().map_err(message)?;
        temp.persist_noclobber(dest).map_err(|_| path_error)?;
        Ok(())
    }

    /// Publish the reviewed snapshot, never the active library or live Word selection.
    pub(crate) fn save(&self, kind: Output, destination: &Path) -> Result<()> {
        if !self.allowed.contains(&kind) {
            return Err(label("unsupported"));
        }
        let doc = self.doc.as_ref().ok_or(label("unsupported"))?;
        if self.draft {
            let layout = self.layout.as_ref().ok_or(label("format-error"))?;
            return match kind {
                Output::WordStandard => doc.word_rendered_copy(destination, &layout.rendered),
                Output::Submission | Output::Odt => {
                    doc.submission_rendered_copy(destination, &layout.rendered)
                }
                Output::Csl => doc.csl_copy(destination, &layout.rendered, &layout.snapshot),
                Output::BibTex => Err(Error::Unsupported),
                Output::Pdf => return self.save_pdf(doc, destination),
            }
            .map_err(message);
        }
        match kind {
            Output::Csl => {
                let layout = self.layout.as_ref().ok_or(label("format-error"))?;
                doc.csl_copy(destination, &layout.rendered, &layout.snapshot)
            }
            Output::Submission => doc.submission_copy(destination),
            Output::WordStandard => doc.word_standard_copy(destination),
            Output::Pdf | Output::Odt => Err(Error::Unsupported),
            Output::BibTex => {
                doc.check_current().map_err(message)?;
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
    let csl = dir.join(Output::Csl.suffix());
    native.save(Output::Csl, &csl)?;
    let reread = inspect(&csl, style, "en-US")?;
    if reread.allowed.contains(&Output::WordStandard)
        || reread.counts != native.counts
        || reread.after != native.after
    {
        return Err(label("mismatch"));
    }
    reread.save(Output::Submission, &dir.join(Output::Submission.suffix()))?;
    reread.save(Output::BibTex, &dir.join("recovered.bib"))?;
    native.save(
        Output::WordStandard,
        &dir.join(Output::WordStandard.suffix()),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_word_docx::{Field, Inventory};
    #[test]
    fn privacy_diagnostics_identify_detected_fields_only() {
        assert_eq!(privacy_notice(&[]), None);
        let fields = [PrivacyField::Creator, PrivacyField::Thumbnail];
        assert_eq!(
            privacy_notice(&fields),
            Some(format!(
                "{} {} / {}",
                label("privacy"),
                label("privacy-creator"),
                label("privacy-thumbnail")
            ))
        );
    }

    #[test]
    fn diagnostics_give_the_site_and_tag_without_echoing_manuscript_text() {
        let doc = Inventory {
            sources: vec![],
            citations: ["A", "B", "A"]
                .iter()
                .map(|tag| Field {
                    tags: vec![tag.to_string()],
                    text: "private".into(),
                    locked: false,
                    code: format!("CITATION {tag}"),
                })
                .collect(),
            ..Default::default()
        };
        let message = diagnose(&doc, Error::Unresolved);
        assert!(
            message.contains("#1")
                && message.contains("#3")
                && message.contains("A")
                && message.contains("#2")
                && message.contains("B")
        );
        assert!(!message.contains("private"));
    }

    #[test]
    fn localized_warnings_are_linked_to_the_correct_reference() {
        use reference_citation::Warning;
        use reference_domain::ReferenceId;
        let entries = warning_lines(
            &[Warning {
                id: ReferenceId(2),
                message: "Missing year".into(),
            }],
            &[ReferenceId(2), ReferenceId(1)],
        );
        assert!(
            entries.contains("#1") && !entries.contains("Missing year") && !entries.contains("#2")
        );
    }
}
