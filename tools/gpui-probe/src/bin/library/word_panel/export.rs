//! Output permissions are specific to the exact preview shown in this window.
use super::*;

fn suffix(kind: Output) -> &'static str {
    match kind {
        Output::Csl => "csl.docx",
        Output::Submission => "submission.docx",
        Output::EndNote => "endnote.docx",
        Output::BibTex => "references.bib",
    }
}

impl Panel {
    pub(super) fn allowed(&self, kind: Output) -> bool {
        !self.blocked()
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
        let name = format!("{stem}-{}", suffix(kind));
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
        let (Some(source), Some(comparison), Some(expected)) =
            (self.source.clone(), self.comparison.as_ref(), self.observed)
        else {
            return;
        };
        let preview = comparison.preview.clone();
        self.locked = true;
        self.notify(label("saving"), false, cx);
        let task = cx.background_spawn(async move {
            let extension = if kind == Output::BibTex {
                "bib"
            } else {
                "docx"
            };
            state::fresh(&source, &destination, extension).map_err(|_| label("save-path-error"))?;
            if stamp(&source)? != expected {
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
                        let saved = if kind == Output::EndNote {
                            "endnote-saved"
                        } else if kind == Output::BibTex {
                            "bib-saved"
                        } else {
                            "saved"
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
