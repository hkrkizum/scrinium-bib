//! Save the immutable preview before handing a print page to the browser.

use gpui::{Context, PromptButton, PromptLevel, Window};
use reference_citation::{Error, Rendered, Result, output::Document};
use std::path::{Path, PathBuf};

use super::{Done, Manager, Output, Picker, document, invalid};
use crate::ui::{config, label};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    Text,
    Html,
    Rtf,
    Print,
}

impl Format {
    pub(super) fn name(self, output: Output) -> &'static str {
        match (output, self) {
            (Output::Citation, Self::Text) => "citation.txt",
            (Output::Citation, Self::Html) => "citation.html",
            (Output::Citation, Self::Rtf) => "citation.rtf",
            (Output::Citation, Self::Print) => "citation-print.html",
            (Output::Bibliography, Self::Text) => "bibliography.txt",
            (Output::Bibliography, Self::Html) => "bibliography.html",
            (Output::Bibliography, Self::Rtf) => "bibliography.rtf",
            (Output::Bibliography, Self::Print) => "bibliography-print.html",
        }
    }

    pub(super) fn path(self, mut path: PathBuf) -> Result<PathBuf> {
        let ext = match self {
            Self::Text => "txt",
            Self::Rtf => "rtf",
            Self::Html | Self::Print => "html",
        };
        if path.extension().is_none() && !path.set_extension(ext) {
            return Err(invalid("csl-path-invalid"));
        }
        if !path
            .extension()
            .is_some_and(|current| current.eq_ignore_ascii_case(ext))
        {
            return Err(invalid("csl-save-extension"));
        }
        // A Win32 alternate data stream must never be used as the print target.
        #[cfg(windows)]
        if path
            .file_name()
            .is_some_and(|f| f.as_encoded_bytes().contains(&b':'))
        {
            return Err(invalid("csl-path-invalid"));
        }
        // A relative path starting with '-' must not be an option to xdg-open.
        Ok(std::path::absolute(path)?)
    }

    fn write(self, path: &Path, output: Output, result: &Rendered) -> Result<&'static str> {
        let (rows, indent) = match output {
            Output::Citation => (&result.citations, false),
            Output::Bibliography => (&result.bibliography, result.hanging_indent),
        };
        match self {
            Self::Text | Self::Html => {
                let doc = document(result, output)?;
                doc.save(path, self == Self::Html)?;
                if self == Self::Text && doc.lossy {
                    return Ok("csl-save-lossy");
                }
            }
            Self::Rtf => Document::save_rtf(path, rows, indent)?,
            Self::Print => {
                Document::save_printable(path, rows, indent)?;
                return Ok("csl-print-saved");
            }
        }
        Ok("csl-save-ok")
    }

    pub(super) fn save(
        self,
        path: PathBuf,
        output: Output,
        result: &Rendered,
        remember: Option<&str>,
    ) -> Result<Done> {
        let path = self.path(path)?;
        let key = self.write(&path, output, result).map_err(|err| match err {
            Error::Io(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                invalid("csl-save-existing")
            }
            err => err,
        })?;
        let key = if remember.is_some_and(|id| config::remember_style(id).is_err()) {
            "csl-recent-failed"
        } else {
            key
        };
        Ok(Done::Saved(
            format!("{} {}", label(key), path.display()),
            config::recent_styles(),
            (self == Self::Print).then_some(path),
        ))
    }
}

impl Manager {
    pub(super) fn prompt_print(
        &mut self,
        output: Output,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = window.prompt(
            PromptLevel::Info,
            label("csl-print-title"),
            Some(label("csl-print-info")),
            &[
                PromptButton::cancel(label("cancel")),
                PromptButton::new(label("csl-print-choose")),
            ],
            cx,
        );
        self.busy = true;
        let generation = self.runtime.generation;
        cx.spawn_in(window, async move |view, cx| {
            let confirmed = matches!(answer.await, Ok(1));
            // Closing the manager cancels the prompt and all associated I/O.
            let _ = view.update_in(cx, |this, window, cx| {
                if generation != this.runtime.generation {
                    return;
                }
                this.busy = false;
                if confirmed && !this.discard_stale(cx) {
                    this.pick(Picker::Save(output, Format::Print), window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
