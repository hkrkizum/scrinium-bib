//! Output permissions are specific to the exact preview shown in this window.
use super::*;
use crate::services::publishing::projects::ProjectFormat;
use gpui_kit::component::WindowExt as _;

type Choice = (Output, &'static str, &'static str);

fn confirm_destination(path: Option<PathBuf>, allowed: bool) -> Result<Option<PathBuf>, Failure> {
    if path.is_some() && !allowed {
        return Err(Failure::Label("save-interrupted"));
    }
    Ok(path)
}

// Keep format-specific actions visible even while a saved draft is unresolved.
// Actual save permissions come only from the currently displayed preview.
pub(super) fn choices(source: &Path, draft: bool) -> &'static [Choice] {
    const CSL: Choice = (Output::Csl, "csl", "csl-tip");
    const PDF: Choice = (Output::Pdf, "pdf", "pdf-tip");
    match (ProjectFormat::manuscript(source), draft) {
        (Some(ProjectFormat::Odt), true) => &[(Output::Odt, "odt", "odt-tip"), PDF],
        (Some(ProjectFormat::Word), true) => &[
            CSL,
            (Output::Submission, "submission", "draft-submit"),
            (Output::WordStandard, "word-standard", "draft-standard"),
            PDF,
        ],
        (Some(ProjectFormat::Word), false) => &[
            CSL,
            (Output::Submission, "submission", "submission-tip"),
            (Output::WordStandard, "word-standard", "word-standard-tip"),
            (Output::BibTex, "bibtex", "bibtex-tip"),
        ],
        _ => &[],
    }
}

impl Panel {
    pub(super) fn allowed(&self, kind: Output) -> bool {
        !self.blocked()
            // During a save the last visible sheet can precede the new snapshot.
            && !self.pages.loading()
            && self.session.current
            && self
                .comparison
                .as_ref()
                .is_some_and(|c| c.preview.allowed.contains(&kind))
    }

    pub(super) fn save(&mut self, kind: Output, window: &mut Window, cx: &mut Context<Self>) {
        if !self.allowed(kind) || self.path.read(cx).is_composing() {
            return;
        }
        let Some(source) = &self.source else {
            return;
        };
        let Some(parent) = source.parent() else {
            return;
        };
        let stem = source
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Scrinium");
        let name = format!("{stem}-{}", kind.suffix());
        let pending = cx.prompt_for_new_path(parent, Some(&name));
        self.session.stop_poll();
        self.locked = true;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let answer = pending.await;
            // A closed window cannot authorize a save.
            let _ = view.update_in(cx, |this, window, cx| {
                this.locked = false;
                cx.notify();
                let Ok(Ok(choice)) = answer else {
                    return this.notify(Notice::Key("save-prompt-error"), true, cx);
                };
                match confirm_destination(choice, this.allowed(kind)) {
                    Ok(Some(path)) => this.publish(kind, path, cx),
                    Ok(None) => {}
                    Err(error) => {
                        // Auto-refresh can immediately replace the inline status.
                        window.push_notification(
                            crate::ui::feedback::Toast::warning(error.label()),
                            cx,
                        );
                        this.notify(Notice::Error(error), true, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn publish(&mut self, kind: Output, destination: PathBuf, cx: &mut Context<Self>) {
        let (Some(source), Some(comparison), Some(expected)) = (
            self.source.clone(),
            self.comparison.as_ref(),
            self.observed.clone(),
        ) else {
            return;
        };
        let preview = comparison.preview.clone();
        let target = self.target.clone().filter(|t| t.path == source);
        self.locked = true;
        self.notify(Notice::Key("saving"), false, cx);
        let task = cx.background_spawn(async move {
            let path_error = Failure::Document(reference_word_docx::Error::Destination);
            let (_, extension) = kind.suffix().rsplit_once('.').ok_or(path_error)?;
            state::fresh(&source, &destination, extension).map_err(|_| path_error)?;
            if stamp(&source)? != expected.file {
                return Err(Failure::Document(reference_word_docx::Error::Changed));
            }
            // The backend repeats the fingerprint check and publishes exclusively.
            let mut warning = None;
            let receipt = match (&target, preview.revision(), kind) {
                (
                    Some(t),
                    Some(revision),
                    Output::Submission | Output::Pdf | Output::Odt | Output::Csl,
                ) => {
                    let result = t.current().ok().and_then(|p| {
                        crate::services::operations::record::rendered(t.database(), &p, revision)
                            .ok()
                    });
                    if result.is_none() {
                        warning = Some(crate::ui::label("record-not-rendered").to_owned());
                    }
                    result
                }
                _ => None,
            };
            preview.save(kind, &destination)?;
            if let Some(save) = receipt
                && (!preview.source_current() || save(&destination).is_err())
            {
                warning = Some(crate::ui::label("record-not-rendered").to_owned());
            }
            if !matches!(kind, Output::Pdf | Output::BibTex) {
                let privacy = crate::services::word_documents::inspect_privacy(&destination)
                    .unwrap_or_else(|_| Some(crate::ui::label("record-metadata").to_owned()));
                if let Some(note) = privacy {
                    warning = Some(format!("{} {note}", warning.unwrap_or_default()));
                }
            }
            Ok((destination, warning))
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            // Only the originating document window can display this result.
            let _ = view.update(cx, |this, cx| {
                this.locked = false;
                match result {
                    Ok((path, warning)) => {
                        let saved = match kind {
                            Output::WordStandard => "word-standard-saved",
                            Output::BibTex => "bib-saved",
                            Output::Pdf => "pdf-saved",
                            Output::Csl | Output::Submission | Output::Odt => "saved",
                        };
                        this.notify(
                            Notice::Text(format!(
                                "{}  {}  {}",
                                label(saved),
                                path.display(),
                                warning.as_deref().unwrap_or_default()
                            )),
                            warning.is_some(),
                            cx,
                        );
                    }
                    Err(error) => {
                        if error.invalidates_preview() {
                            this.session.invalidate();
                            this.observed = None;
                        }
                        this.notify(Notice::Error(error), true, cx);
                    }
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_observation_keeps_the_reason_until_it_is_displayed() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        assert_eq!(
            stamp(&folder.path().join("missing.docx")),
            Err(Failure::Missing)
        );
        assert!(!matches!(
            Notice::Text(label("reading").to_owned()),
            Notice::Reading
        ));
        assert_eq!(Notice::Reading.text(), label("reading"));
        assert_eq!(Notice::Ready.text(), label("ready"));
        Ok(())
    }

    #[test]
    fn a_save_invalidated_during_the_prompt_is_distinct_from_cancel() {
        let mut session = Session::default();
        let read = session.begin(Trigger::Changed).unwrap_or_default();
        assert!(session.finish(read, true));
        session.stop_poll();
        let choice = Some(PathBuf::from("draft-formatted.pdf"));
        assert_eq!(
            confirm_destination(choice.clone(), session.current),
            Ok(choice.clone())
        );
        session.changed_on_disk();
        session.settled();
        assert_eq!(confirm_destination(None, session.current), Ok(None));
        assert_eq!(
            confirm_destination(choice, session.current),
            Err(Failure::Label("save-interrupted"))
        );
        assert_ne!(label("save-interrupted"), "save-interrupted");
    }

    #[test]
    fn output_choices_follow_the_source_and_managed_docx_status() {
        let names = |file: &str, draft| {
            choices(&std::env::temp_dir().join(file), draft)
                .iter()
                .map(|&(kind, key, hint)| {
                    assert_ne!(label(key), key);
                    assert_ne!(label(hint), hint);
                    kind.suffix()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(names("draft.ODT", true), ["formatted.odt", "formatted.pdf"]);
        assert!(names("unregistered.odt", false).is_empty());
        assert_eq!(
            names("draft.docx", true),
            [
                "csl.docx",
                "submission.docx",
                "word-standard.docx",
                "formatted.pdf"
            ]
        );
        assert_eq!(
            names("original.docx", false),
            [
                "csl.docx",
                "submission.docx",
                "word-standard.docx",
                "references.bib"
            ]
        );
    }

    #[test]
    fn odt_messages_do_not_suggest_word_fields_or_docx_actions() {
        for key in ["odt", "odt-tip", "odt-info", "title", "heading"] {
            assert_ne!(label(key), key);
            assert!(!label(key).contains("Word") && !label(key).contains("DOCX"));
        }
    }

    #[test]
    fn standard_docx_describes_what_is_saved_without_a_vendor_workflow() {
        assert_eq!(label("word-standard"), "Word \u{6a19}\u{6e96} DOCX");
        for key in ["word-standard-tip", "word-standard-saved", "snapshot"] {
            let text = label(key);
            assert_ne!(text, key);
            assert!(!text.contains("EndNote") && !text.contains("CWYW"));
        }
    }
}
