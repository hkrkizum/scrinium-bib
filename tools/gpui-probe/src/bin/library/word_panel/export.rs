//! Output permissions are specific to the exact preview shown in this window.
use super::*;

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
            let _ = view.update_in(cx, |this, _, cx| {
                this.locked = false;
                cx.notify();
                match answer {
                    Ok(Ok(Some(path))) => this.publish(kind, path, cx),
                    Ok(Ok(None)) => {}
                    _ => this.notify(label("save-prompt-error"), true, cx),
                }
            });
        })
        .detach();
    }

    fn publish(&mut self, kind: Output, destination: PathBuf, cx: &mut Context<Self>) {
        if !self.allowed(kind) {
            return;
        }
        let (Some(source), Some(comparison), Some(expected)) = (
            self.source.clone(),
            self.comparison.as_ref(),
            self.observed.clone(),
        ) else {
            return;
        };
        let preview = comparison.preview.clone();
        self.locked = true;
        self.notify(label("saving"), false, cx);
        let task = cx.background_spawn(async move {
            let extension = match kind {
                Output::BibTex => "bib",
                Output::Pdf => "pdf",
                _ => "docx",
            };
            state::fresh(&source, &destination, extension).map_err(|_| label("save-path-error"))?;
            if stamp(&source)? != expected.file {
                return Err(label("changed"));
            }
            // The backend repeats the fingerprint check and publishes exclusively.
            preview.save(kind, &destination)?;
            Ok(destination)
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            // Only the originating document window can display this result.
            let _ = view.update(cx, |this, cx| {
                this.locked = false;
                match result {
                    Ok(path) => {
                        let saved = match kind {
                            Output::WordStandard => "word-standard-saved",
                            Output::BibTex => "bib-saved",
                            Output::Pdf => "pdf-saved",
                            Output::Csl | Output::Submission => "saved",
                        };
                        this.notify(format!("{}  {}", label(saved), path.display()), false, cx);
                    }
                    Err(error) => {
                        if error != label("save-path-error") {
                            this.session.invalidate();
                            this.observed = None;
                        }
                        this.notify(error, true, cx);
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
    fn standard_docx_describes_what_is_saved_without_a_vendor_workflow() {
        assert_eq!(label("word-standard"), "Word \u{6a19}\u{6e96} DOCX");
        for key in ["word-standard-tip", "word-standard-saved", "snapshot"] {
            let text = label(key);
            assert_ne!(text, key);
            assert!(!text.contains("EndNote") && !text.contains("CWYW"));
        }
    }
}
