//! Read-only document review shared by the desktop panel and synthetic E2E.
pub(super) mod drafts;
pub mod reading;
use super::word_pages::{self, WorkerProgram};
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

pub type Result<T> = std::result::Result<T, Failure>;

/// Worker results can outlive a language switch. Keep the failure kind until
/// presentation so translations never decide whether a preview is still valid.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Failure {
    Missing,
    Document(Error),
    Review(Issue),
    /// The host-selected PDF worker failed or is unavailable.
    PdfWorker(std::io::ErrorKind),
    Label(&'static str),
}

impl Failure {
    /// Retry once when the editor may be replacing a file on disk.
    pub fn retryable(self) -> bool {
        matches!(
            self,
            Self::Missing | Self::Document(Error::Changed | Error::Io | Error::Invalid)
        )
    }

    /// A temporary read failure can recover without a timestamp change.
    pub fn discard_observation(self) -> bool {
        self == Self::Document(Error::Io)
    }

    /// Destination and worker errors leave the reviewed source intact.
    pub fn invalidates_preview(self) -> bool {
        !matches!(
            self,
            Self::Document(Error::Destination) | Self::PdfWorker(_)
        )
    }

    /// Resolve the error in the current display language.
    pub fn label(self) -> &'static str {
        match self {
            Self::Missing => label("missing"),
            Self::Document(error) => message(error),
            Self::Review(error) => issue(error),
            Self::PdfWorker(_) => label("pdf-error"),
            Self::Label(key) => label(key),
        }
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Document(error)
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

impl std::error::Error for Failure {}

pub fn label(name: &'static str) -> &'static str {
    crate::i18n::word(name).unwrap_or(name)
}

/// All style inputs are supplied by the caller, including the catalog location.
#[derive(Clone)]
pub struct Rendering<'a> {
    /// Trusted worker selected by the host for proof pages and PDF output.
    pub worker: WorkerProgram,
    pub directory: std::path::PathBuf,
    pub style: &'a str,
    pub revision: &'a str,
    pub locale: &'a str,
    pub warning: fn(&str) -> String,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Output {
    Csl,
    Submission,
    Odt,
    WordStandard,
    BibTex,
    Pdf,
}

impl Output {
    /// Filename suffix for a new copy. The original manuscript name comes first.
    pub fn suffix(self) -> &'static str {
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

/// The read-only comparison behind a reviewed manuscript.
pub struct Preview {
    worker: WorkerProgram,
    pub reading: Option<reading::Reading>,
    pub before: String,
    pub after: String,
    pub report: String,
    pub counts: (usize, usize),
    pub allowed: Vec<Output>,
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

pub struct Styles {
    pub rows: Vec<(String, String, String)>,
    pub issue: Option<&'static str>,
}

fn pinned(
    catalog: &Catalog,
    id: &str,
    revision: &str,
) -> Result<reference_citation::catalog::Resolved> {
    let style = catalog
        .resolve(id)
        .map_err(|_| Failure::Label("style-missing"))?;
    if !revision.is_empty() && style.revision != revision {
        return Err(Failure::Label("style-replaced"));
    }
    Ok(style)
}

/// A missing or replaced library default requires an explicit local selection.
/// Dependent styles must also match the revision of their independent parent.
pub fn styles(directory: &Path, preferred: &str, revision: &str) -> Result<Styles> {
    let catalog = Catalog::open(directory).map_err(|_| Failure::Label("catalog"))?;
    let issue = match pinned(&catalog, preferred, revision) {
        Ok(_) => None,
        Err(Failure::Label(key)) => Some(key),
        Err(error) => return Err(error),
    };
    let mut rows = catalog
        .styles()
        .iter()
        .filter_map(|style| {
            let version = if style.parent.is_some() {
                catalog.resolve(&style.id).ok()?.revision
            } else {
                style.revision.clone()
            };
            Some((style.id.clone(), style.title.clone(), version))
        })
        .collect::<Vec<_>>();
    rows.sort_by_key(|(id, _, _)| id != preferred);
    Ok(Styles { rows, issue })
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
    translate: fn(&str) -> String,
) -> String {
    let numbers = ids
        .iter()
        .enumerate()
        .map(|(i, id)| (id, i + 1))
        .collect::<std::collections::HashMap<_, _>>();
    let mut lines = vec![format!("{} ({})", label("warnings"), warnings.len())];
    for warning in warnings.iter().take(100) {
        let note = translate(&warning.message);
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
pub(super) fn inspect(path: &Path, rendering: Rendering<'_>) -> Result<Preview> {
    let doc = Document::open(path)?;
    if doc.inventory().citations.is_empty() {
        return Err(Failure::Label("no-project"));
    }
    prepare(doc, rendering, false)
}

/// Return the metadata categories found in a source or a published copy.
pub fn inspect_privacy(path: &Path) -> Result<Option<String>> {
    let document = Document::open(path)?;
    let fields = document.privacy_fields()?;
    document.check_current()?;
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

fn prepare(doc: Document, rendering: Rendering<'_>, draft: bool) -> Result<Preview> {
    let Rendering {
        worker,
        directory,
        style,
        revision,
        locale,
        warning,
    } = rendering;
    let info = doc.inventory();
    let before = comparison(
        info.citations.iter().map(|c| c.text.clone()),
        info.bibliography
            .as_ref()
            .map(|b| b.text.clone())
            .unwrap_or_default(),
    );
    let mut report = Vec::new();
    if let Some(note) = privacy_notice(&doc.privacy_fields()?) {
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
            worker,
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
    let review = Review::read(info).map_err(Failure::Review)?;
    let counts = (info.citations.len(), review.references.len());
    let mut allowed = Vec::new();
    if !draft {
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
    if !draft && info.bibliography.is_none() {
        report.push(label("bib-missing").into());
    }
    if !draft
        && info.citations.iter().all(|c| !c.text.trim().is_empty())
        && info
            .bibliography
            .as_ref()
            .is_none_or(|b| !b.text.trim().is_empty())
    {
        allowed.push(Output::Submission);
    }
    let resolved = Catalog::open(&directory)
        .map_err(|_| Failure::Label("catalog"))
        .and_then(|c| pinned(&c, style, revision));
    if !revision.is_empty()
        && let Err(error) = &resolved
    {
        return Err(*error);
    }
    let layout =
        resolved.map_err(|_| Issue::Format).and_then(|resolved| {
            if review.previous.as_ref().is_some_and(|p| {
                p.id == style && p.locale == locale && p.revision != resolved.revision
            }) {
                report.push(label("rev-changed").into());
            }
            review.render(&resolved, locale)
        });
    let (layout, after) = match layout {
        Ok(layout) => {
            if draft {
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
                report.push(warning_lines(
                    &layout.warnings,
                    &layout.bibliography_ids,
                    warning,
                ));
            }
            if doc.is_odt() {
                allowed.extend([Output::Odt, Output::Pdf]);
            } else if !info.group_pages.is_empty() {
                allowed.extend([Output::Submission, Output::Pdf]);
            } else {
                allowed.push(Output::Csl);
                if draft {
                    allowed.extend([Output::WordStandard, Output::Submission, Output::Pdf]);
                }
            }
            (Some(layout), after)
        }
        Err(e) => (None, issue(e).to_string()),
    };
    let doc = if let Some(layout) = &layout {
        let selected = layout.revision.clone();
        doc.with_publish_guard(move || {
            Catalog::open(&directory)
                .is_ok_and(|catalog| pinned(&catalog, &selected.id, &selected.revision).is_ok())
        })
    } else {
        doc
    };
    let recovery = (!draft)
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
    Ok(Preview {
        worker,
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
    pub fn revision(&self) -> Option<&reference_word_docx::review::Revision> {
        self.layout.as_ref().map(|layout| &layout.revision)
    }

    /// Recheck the file bytes and resolved project, including a dictionary
    /// replaced with one having the same length and modification time.
    pub fn source_current(&self) -> bool {
        if let Some(doc) = &self.doc {
            return doc.check_publication().is_ok();
        }
        self.original
            .as_ref()
            .is_some_and(|proof| proof.check_current().is_ok())
    }

    /// A proof of literal draft markers must never be offered as a PDF.
    pub fn unformatted(&self) -> bool {
        self.original.is_some()
    }

    fn snapshot(&self) -> Result<Vec<u8>> {
        if !self.allowed.contains(&Output::Pdf) {
            return Err(Failure::Label("page-unavailable"));
        }
        let doc = self
            .doc
            .as_ref()
            .ok_or(Failure::Document(Error::Unsupported))?;
        let layout = self.layout.as_ref().ok_or(Failure::Label("format-error"))?;
        doc.submission_bytes(&layout.rendered)
            .map_err(Failure::from)
    }

    /// Open the proof using the same worker as the reviewed PDF.
    pub fn book(&self) -> Result<word_pages::Book> {
        let bytes = match &self.original {
            Some(draft) => draft.read()?,
            None => self.snapshot()?,
        };
        Ok(word_pages::Book::with_program(bytes, self.worker.clone()))
    }

    fn save_pdf(&self, doc: &Document, dest: &Path) -> Result<()> {
        use std::io::Write;
        let path_error = Failure::Document(Error::Destination);
        let parent = dest.parent().ok_or(path_error)?;
        if !dest
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
            || dest.try_exists().map_err(|_| path_error)?
        {
            return Err(path_error);
        }
        let pdf = word_pages::pdf_with_program(self.snapshot()?, &self.worker)
            .map_err(|error| Failure::PdfWorker(error.kind()))?;
        let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| path_error)?;
        temp.write_all(&pdf)
            .and_then(|()| temp.as_file().sync_all())
            .map_err(|_| Failure::Document(Error::Io))?;
        doc.check_publication()?;
        temp.persist_noclobber(dest).map_err(|_| path_error)?;
        Ok(())
    }

    /// Publish the reviewed snapshot, never the active library or live Word selection.
    pub(super) fn save(&self, kind: Output, destination: &Path) -> Result<()> {
        if !self.allowed.contains(&kind) {
            return Err(Failure::Document(Error::Unsupported));
        }
        let doc = self
            .doc
            .as_ref()
            .ok_or(Failure::Document(Error::Unsupported))?;
        if self.draft {
            let layout = self.layout.as_ref().ok_or(Failure::Label("format-error"))?;
            return match kind {
                Output::WordStandard => doc.word_rendered_copy(destination, &layout.rendered),
                Output::Submission | Output::Odt => {
                    doc.submission_rendered_copy(destination, &layout.rendered)
                }
                Output::Csl => doc.csl_copy(destination, &layout.rendered, &layout.snapshot),
                Output::BibTex => Err(Error::Unsupported),
                Output::Pdf => return self.save_pdf(doc, destination),
            }
            .map_err(Failure::from);
        }
        match kind {
            Output::Csl => {
                let layout = self.layout.as_ref().ok_or(Failure::Label("format-error"))?;
                doc.csl_copy(destination, &layout.rendered, &layout.snapshot)
            }
            Output::Submission => doc.submission_copy(destination),
            Output::WordStandard => doc.word_standard_copy(destination),
            Output::Pdf | Output::Odt => Err(Error::Unsupported),
            Output::BibTex => {
                doc.check_publication()?;
                return self
                    .recovery
                    .as_ref()
                    .ok_or(Failure::Label("bib-error"))?
                    .save(destination)
                    .map_err(|_| Failure::Document(Error::Destination));
            }
        }
        .map_err(Failure::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_word_docx::{Field, Inventory};

    #[test]
    fn changed_or_missing_default_requires_a_deliberate_manuscript_style_selection()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let id = "http://www.zotero.org/styles/nlm-citation-sequence";
        let catalog = Catalog::open(dir.path())?;
        let selected = catalog.resolve(id)?;
        let good = styles(dir.path(), id, &selected.revision)?;
        assert_eq!(good.issue, None);
        assert_eq!(good.rows.first().map(|s| s.0.as_str()), Some(id));
        assert!(styles(dir.path(), id, "")?.issue.is_none());
        let missing = styles(dir.path(), "urn:missing", "")?;
        assert_eq!(missing.issue, Some("style-missing"));
        let changed = styles(dir.path(), id, "old")?;
        assert_eq!(changed.issue, Some("style-replaced"));
        assert!(!changed.rows.is_empty());
        assert_eq!(
            pinned(&catalog, id, "old"),
            Err(Failure::Label("style-replaced"))
        );
        assert_eq!(
            pinned(&catalog, "urn:missing", "old"),
            Err(Failure::Label("style-missing"))
        );
        Ok(())
    }

    #[test]
    fn document_decisions_depend_only_on_the_error_kind() {
        for error in [Error::Io, Error::Changed, Error::Invalid] {
            let failure = Failure::from(error);
            assert!(failure.retryable());
            assert_eq!(failure.discard_observation(), error == Error::Io);
            assert!(failure.invalidates_preview());
        }
        assert!(Failure::Missing.retryable());
        let destination = Failure::from(Error::Destination);
        assert!(!destination.retryable());
        assert!(!destination.invalidates_preview());
        assert_eq!(destination.label(), label("save-path-error"));
        // An unrelated translation cannot give an error special handling.
        let other = Failure::Label("save-path-error");
        assert_eq!(other.label(), destination.label());
        assert!(!other.retryable());
        assert!(other.invalidates_preview());
    }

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
            |key| crate::i18n::styles(key).unwrap_or(key).to_owned(),
        );
        assert!(
            entries.contains("#1") && !entries.contains("Missing year") && !entries.contains("#2")
        );
    }
}
