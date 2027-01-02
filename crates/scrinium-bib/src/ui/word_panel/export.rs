//! Output permissions are specific to the exact preview shown in this window.
use super::*;
use crate::services::operations::documents::{Published, Recipient, Warning};
use crate::services::publishing::projects::ProjectFormat;
use crate::ui::feedback::Toast;
use gpui_kit::component::WindowExt as _;
use std::sync::Weak;

type Choice = (Output, &'static str, &'static str);

fn confirm_destination<T>(
    path: Option<PathBuf>,
    prompt: &Weak<T>,
    displayed: Option<&Arc<T>>,
    composing: bool,
) -> Result<Option<(Arc<T>, PathBuf)>, Failure> {
    let Some(path) = path else {
        return Ok(None);
    };
    let preview = prompt
        .upgrade()
        .filter(|p| !composing && displayed.is_some_and(|current| Arc::ptr_eq(current, p)))
        .ok_or(Failure::Label("save-interrupted"))?;
    Ok(Some((preview, path)))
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
    pub(super) fn preview_for(&self, kind: Output) -> Option<&Arc<Preview>> {
        // During a save the last visible sheet can precede the new snapshot.
        if self.blocked() || self.pages.loading() || !self.session.current {
            return None;
        }
        let preview = &self.comparison.as_ref()?.preview;
        preview.allowed.contains(&kind).then_some(preview)
    }

    pub(super) fn save(&mut self, kind: Output, window: &mut Window, cx: &mut Context<Self>) {
        if self.path.read(cx).is_composing() {
            return;
        }
        let Some(preview) = self.preview_for(kind) else {
            return;
        };
        let prompt = Arc::downgrade(preview);
        let source = preview.source();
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
                match confirm_destination(
                    choice,
                    &prompt,
                    this.preview_for(kind),
                    this.path.read(cx).is_composing(),
                ) {
                    Ok(Some((preview, path))) => this.publish(preview, kind, path, cx),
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

    fn publish(
        &mut self,
        preview: Arc<Preview>,
        kind: Output,
        destination: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.locked = true;
        self.notify(Notice::Key("saving"), false, cx);
        let main = crate::ui::dock::main_handle(cx);
        let view = cx.weak_entity();
        let task = cx.background_spawn(async move { preview.publish(kind, &destination) });
        // Once authorized, the write and its result belong to the application.
        App::spawn(cx, async move |cx| {
            let result = task.await;
            // Only closing the application itself can remove both destinations.
            let _ = documents::deliver(&result, |recipient, outcome| {
                let (notice, attention) = publication_notice(kind, outcome);
                match recipient {
                    Recipient::Requester => view
                        .update(cx, |this, cx| {
                            this.locked = false;
                            if let Err(error) = outcome
                                && error.invalidates_preview()
                            {
                                this.session.invalidate();
                                this.observed = None;
                            }
                            this.notify(notice, attention, cx);
                            crate::widgets::dismiss::visible(cx.entity_id(), main, cx)
                                .is_some_and(|host| cx.active_window() == Some(host))
                        })
                        .unwrap_or(false),
                    Recipient::Application => main
                        .update(cx, |_, window, cx| {
                            let message = notice.text().to_owned();
                            let toast = if outcome.is_err() {
                                Toast::error(message)
                            } else if attention {
                                Toast::warning(message)
                            } else {
                                Toast::success(message)
                            };
                            let transient = !attention && window.is_window_active();
                            window.push_notification(toast.autohide(transient), cx);
                        })
                        .is_ok(),
                }
            });
        })
        .detach();
    }
}

fn publication_notice(kind: Output, result: &Result<Published, Failure>) -> (Notice, bool) {
    let published = match result {
        Ok(saved) => saved,
        Err(error) => return (Notice::Error(*error), true),
    };
    let saved = match kind {
        Output::WordStandard => "word-standard-saved",
        Output::BibTex => "bib-saved",
        Output::Pdf => "pdf-saved",
        Output::Csl | Output::Submission | Output::Odt => "saved",
    };
    let mut text = format!("{}  {}", label(saved), published.path.display());
    let warnings = published.warnings();
    for warning in &warnings {
        text.push_str("  ");
        text.push_str(match warning {
            Warning::Rendering => crate::ui::label("record-not-rendered"),
            Warning::Metadata => crate::ui::label("record-metadata"),
            Warning::Privacy(note) => note,
        });
    }
    (Notice::Text(text), !warnings.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_export_reports_the_saved_copy_and_each_warning_together() {
        let outcome = Ok(documents::Published {
            path: PathBuf::from("paper.odt"),
            rendering_unverified: true,
            privacy: Ok(Some("Creator".to_owned())),
        });
        let (notice, attention) = publication_notice(Output::Odt, &outcome);
        assert!(attention);
        assert!(notice.text().contains("paper.odt"));
        assert!(
            notice
                .text()
                .contains(crate::ui::label("record-not-rendered"))
        );
        assert!(notice.text().contains("Creator"));
        let (notice, attention) = publication_notice(Output::Odt, &Err(Failure::Missing));
        assert!(attention);
        assert_eq!(notice.text(), Failure::Missing.label());
    }

    #[test]
    fn source_observation_keeps_the_reason_until_it_is_displayed() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        assert_eq!(
            crate::services::operations::sources::stamp(&folder.path().join("missing.docx")),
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
    fn a_pending_save_cannot_survive_composition_a_replacement_or_a_closed_preview() {
        let displayed = Arc::new("paper");
        let prompt = Arc::downgrade(&displayed);
        let choice = Some(PathBuf::from("paper.pdf"));
        let interrupted = Err(Failure::Label("save-interrupted"));
        assert_eq!(
            confirm_destination(choice.clone(), &prompt, Some(&displayed), true),
            interrupted
        );
        let refreshed = Arc::new("paper");
        assert_eq!(
            confirm_destination(choice.clone(), &prompt, Some(&refreshed), false),
            interrupted
        );
        drop(displayed);
        assert!(prompt.upgrade().is_none());
        assert_eq!(
            confirm_destination(choice, &prompt, None, false),
            interrupted
        );
        assert_eq!(confirm_destination(None, &prompt, None, true), Ok(None));
    }

    #[test]
    fn a_save_invalidated_during_the_prompt_is_distinct_from_cancel() {
        let mut session = Session::default();
        let read = session.begin(Trigger::Changed).unwrap_or_default();
        assert!(session.finish(read, true));
        session.stop_poll();
        let choice = PathBuf::from("draft-formatted.pdf");
        let displayed = Arc::new("draft");
        let prompt = Arc::downgrade(&displayed);
        let confirm = |choice, current: bool| {
            confirm_destination(choice, &prompt, current.then_some(&displayed), false)
        };
        assert_eq!(
            confirm(Some(choice.clone()), session.current),
            Ok(Some((displayed.clone(), choice.clone())))
        );
        session.changed_on_disk();
        session.settled();
        assert_eq!(confirm(None, session.current), Ok(None));
        assert_eq!(
            confirm(Some(choice), session.current),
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
