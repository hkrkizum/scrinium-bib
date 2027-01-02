//! Read and publish saved manuscripts using an immutable preview.
#[cfg(debug_assertions)]
pub mod exercise;
pub mod history;

use super::{
    files, record,
    sources::{Key, Observation, Stamp, Target, inspect_latest, records, stamp},
};
use crate::services::{
    publishing::projects,
    word_documents::{Failure, Output, Preview, Rendering, Result, inspect_privacy},
};
use reference_domain::{Reference, ReferenceId};
use reference_word_docx::Error;
use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

#[cfg(test)]
mod tests;

/// An unchanged source yields no update. Keep failed previews with their observation.
type Update = Option<(Observation, Result<Reviewed>)>;

fn transient(result: &Result<Update>) -> bool {
    match result {
        Err(e) | Ok(Some((_, Err(e)))) => {
            e.retryable() || matches!(e, Failure::Label(projects::BUSY))
        }
        _ => false,
    }
}

/// All inputs for one refresh, including the last verified document state.
pub struct Refresh<'a> {
    /// Saved manuscript selected by the caller.
    pub path: &'a Path,
    /// Only the registered source can use its project's references.
    pub target: Option<&'a Target>,
    /// Style revision, language and dictionary for this request.
    pub rendering: Rendering<'a>,
    /// Last completed observation for this source.
    pub baseline: Option<&'a Observation>,
    /// Force verification when a watcher may have missed an update.
    pub verify: bool,
    /// Last successful preview, if still current.
    pub snapshot: Option<&'a Reviewed>,
}

impl Refresh<'_> {
    fn inspect(&self, cancelled: impl Fn() -> bool) -> Result<Update> {
        if self.snapshot.is_some_and(|snapshot| {
            self.baseline != Some(&snapshot.observed) || snapshot.source() != self.path
        }) {
            return Err(Failure::Document(Error::Changed));
        }
        let update = inspect_latest(
            self.path,
            self.target.filter(|target| target.path == self.path),
            self.rendering.clone(),
            self.baseline,
            self.verify,
            self.snapshot.map(|snapshot| &snapshot.preview),
            cancelled,
        )?;
        Ok(update.map(|(observed, result)| {
            let reviewed = result.map(|preview| Reviewed {
                position: preview
                    .reading
                    .as_ref()
                    .and_then(|_| history::Saved::read(self.path)),
                observed: observed.clone(),
                preview,
            });
            (observed, reviewed)
        }))
    }

    /// Retry a transient replacement or busy registry once. The caller supplies
    /// only a clock and a cancellation signal, never a policy decision.
    pub async fn run<F: Future>(
        self,
        cancelled: impl Fn() -> bool,
        wait: impl FnOnce(Duration) -> F,
    ) -> Result<Update> {
        let load = || self.inspect(&cancelled);
        let first = load();
        if transient(&first) && !cancelled() {
            wait(Duration::from_millis(200)).await;
            return load();
        }
        first
    }
}

/// An output that already exists. Neither follow-up failure permits a second write.
pub struct Published {
    /// Newly published file.
    pub path: PathBuf,
    /// A project rendering was requested but could not be attested.
    pub rendering_unverified: bool,
    /// Metadata warning or a failure to inspect the saved copy.
    pub privacy: Result<Option<String>>,
}

/// Issues that need attention after a file has already been written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Warning<'a> {
    /// The project could not verify that the output matches the reviewed draft.
    Rendering,
    /// Metadata inspection failed.
    Metadata,
    /// The saved document contains potentially identifying metadata.
    Privacy(&'a str),
}

impl Published {
    /// Report all follow-up warnings without asking the caller to repeat a save.
    pub fn warnings(&self) -> Vec<Warning<'_>> {
        let mut warnings = Vec::new();
        if self.rendering_unverified {
            warnings.push(Warning::Rendering);
        }
        match &self.privacy {
            Ok(Some(note)) => warnings.push(Warning::Privacy(note)),
            Err(_) => warnings.push(Warning::Metadata),
            Ok(None) => {}
        }
        warnings
    }
}

/// Destinations for the result of an authorized export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recipient {
    /// The visible requester, if still present.
    Requester,
    /// The application that owns the export after confirmation.
    Application,
}

/// Inline status may be replaced by the next preview refresh. Also deliver
/// errors and warnings to the main window for a persistent notification.
/// A rejected notification never causes the export itself to run again.
pub fn deliver(
    result: &Result<Published>,
    mut send: impl FnMut(Recipient, &Result<Published>) -> bool,
) -> bool {
    let visible = send(Recipient::Requester, result);
    let ordinary = result
        .as_ref()
        .is_ok_and(|saved| saved.warnings().is_empty());
    (visible && ordinary) || send(Recipient::Application, result) || visible
}

fn check_destination(input: &Path, expected: Stamp, kind: Output, dest: &Path) -> Result<()> {
    let path_error = Failure::Document(Error::Destination);
    let (_, extension) = kind.suffix().rsplit_once('.').ok_or(path_error)?;
    fresh(input, dest, extension).map_err(|_| path_error)?;
    if stamp(input)? != expected {
        return Err(Failure::Document(Error::Changed));
    }
    Ok(())
}

/// An immutable comparison bound to the exact saved manuscript and project.
/// Read-only access exposes the preview without allowing it to be replaced.
pub struct Reviewed {
    position: Option<history::Saved>,
    observed: Observation,
    preview: Preview,
}

impl std::ops::Deref for Reviewed {
    type Target = Preview;

    fn deref(&self) -> &Preview {
        &self.preview
    }
}

impl Reviewed {
    /// Reading position loaded alongside the manuscript, outside the UI thread.
    pub fn saved_position(&self) -> Option<history::Saved> {
        self.position
    }

    /// Path used to read this comparison and suggest a destination.
    pub fn source(&self) -> &Path {
        &self.observed.inputs.path
    }

    /// Project membership at the time of review, if this was a registered draft.
    pub fn project(&self) -> Option<&projects::Project> {
        self.observed.project.as_deref()
    }

    /// Create one exclusive output from this comparison. A failed follow-up
    /// cannot undo a successful publication or authorize a second write.
    pub fn publish(&self, kind: Output, destination: &Path) -> Result<Published> {
        check_destination(self.source(), self.observed.file, kind, destination)?;
        let project = self.observed.inputs.target.as_ref().zip(self.project());
        let mut rendering_unverified = false;
        let receipt = match (project, self.revision(), kind) {
            (
                Some((target, project)),
                Some(revision),
                Output::Submission | Output::Pdf | Output::Odt | Output::Csl,
            ) => {
                let result = record::rendered(target.database(), project, revision).ok();
                rendering_unverified = result.is_none();
                result
            }
            _ => None,
        };
        self.preview.save(kind, destination)?;
        if let Some(save) = receipt {
            rendering_unverified = !self.source_current() || save(destination).is_err();
        }
        let privacy = if matches!(kind, Output::Pdf | Output::BibTex) {
            Ok(None)
        } else {
            inspect_privacy(destination)
        };
        Ok(Published {
            path: destination.to_path_buf(),
            rendering_unverified,
            privacy,
        })
    }
}

// Check the user-selected path before publishing. The manuscript backend also
// enforces no replacement atomically in case of a race after this check.
fn fresh(input: &Path, dest: &Path, extension: &str) -> io::Result<()> {
    if input == dest
        || !dest.is_absolute()
        || !dest
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(extension))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    match dest.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
    }
}

/// One selected group of citations bound to a manuscript project.
pub struct Selection {
    /// Project authorized by the caller.
    pub target: Target,
    /// Ordered keys and their reviewed IDs.
    pub works: Vec<Key>,
}

/// A verified reference and its preferred attachment, if unambiguous.
pub type Attachment = (ReferenceId, Option<(PathBuf, bool)>);

impl Selection {
    /// Resolve the whole group against the current project.
    pub fn read(&self) -> Option<Vec<Reference>> {
        records(
            self.target.database(),
            &self.target.current().ok()?,
            &self.works,
        )
    }

    /// Recheck the requested key before resolving an attachment for it.
    pub fn pdf(&self, index: usize) -> Option<Attachment> {
        let work = self.works.get(index)?;
        let db = self.target.database();
        records(db, &self.target.current().ok()?, std::slice::from_ref(work))?;
        Some((work.1, files::row_pdf(db, work.1)))
    }
}
