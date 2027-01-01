//! Immutable bibliography snapshots and optional device-local update links.
use crate::services::{
    publishing::{Link, Outcome, Registry, Source, Status},
    snapshot,
};
use reference_citation::quarto::{self, Format};
use reference_domain::Reference;
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

#[cfg(test)]
#[path = "quarto_tests.rs"]
mod tests;

/// The reviewed bytes and the exact records from which they were produced.
pub struct Bibliography {
    works: Arc<Vec<Reference>>,
    export: quarto::Export,
}

/// All variants represent a successful exclusive publication.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Published {
    /// No update link requested.
    Saved,
    /// Automatic updates were enabled.
    Tracked,
    /// Only the follow-up registration failed.
    TrackingFailed,
}

impl Bibliography {
    /// Collapse identical repeats in first-use order and reject conflicting versions.
    pub fn prepare(works: Vec<Reference>) -> reference_citation::Result<Self> {
        let distinct = snapshot::distinct(&works).ok_or_else(|| {
            reference_citation::Error::Invalid("Inconsistent reference versions".into())
        })?;
        let works = match distinct {
            std::borrow::Cow::Owned(unique) => unique,
            std::borrow::Cow::Borrowed(_) => works,
        };
        let export = quarto::prepare(&works)?;
        Ok(Self {
            works: Arc::new(works),
            export,
        })
    }

    /// Keep the original snapshot while changing only the export dialect.
    pub fn dialect(&self, format: Format) -> reference_citation::Result<Self> {
        Ok(Self {
            works: self.works.clone(),
            export: quarto::prepare_as(&self.works, format)?,
        })
    }

    /// Records in first-use order.
    pub fn works(&self) -> &[Reference] {
        &self.works
    }

    /// Format and diagnostics for the current preview.
    pub fn export(&self) -> &quarto::Export {
        &self.export
    }

    /// The exact published keys, including aliases for legacy keys.
    pub fn citation(&self) -> String {
        let keys = self
            .works
            .iter()
            .map(|work| format!("@{}", quarto::citation_key(work.citation_key.publication())))
            .collect::<Vec<_>>()
            .join("; ");
        format!("[{keys}]")
    }

    /// Recheck all records before creating a new file. A registration failure
    /// leaves the output intact and is distinguished from a rejected save.
    pub fn publish(&self, db: &Path, path: &Path, source: Option<Source>) -> Outcome<Published> {
        let dest = destination(path, self.export.format())?;
        if !snapshot::unchanged(db, &self.works) {
            return Err("paper-stale");
        }
        self.export.save(&dest).map_err(|err| match err {
            reference_citation::Error::Io(ref error)
                if error.kind() == io::ErrorKind::AlreadyExists =>
            {
                "quarto-exists"
            }
            _ => "quarto-write",
        })?;
        let Some(source) = source else {
            return Ok(Published::Saved);
        };
        let tracked = Registry::local(db)
            .and_then(|registry| registry.track(&dest, source, &self.works, &self.export));
        Ok(if tracked.is_ok() {
            Published::Tracked
        } else {
            Published::TrackingFailed
        })
    }
}

/// Requested change to a saved output link.
pub enum Command {
    /// Load links without changing them.
    List,
    /// Refresh the link with an optional approval for an exact digest.
    Run(Link, Option<String>),
    /// Disable automatic updates for the link.
    Stop(Link),
}

/// The outcome of the command, independent of the follow-up listing.
pub enum Change {
    /// No change requested.
    Listed,
    /// The link was stopped.
    Stopped,
    /// A refresh completed or requires approval.
    Ran(Box<Link>, Status),
}

/// Failure to refresh the list never invalidates a successful command.
pub struct Links {
    /// Result of the requested command.
    pub change: Change,
    /// Latest link state if available.
    pub links: Outcome<Vec<Link>>,
}

impl Command {
    /// Perform a single command and collect a fresh listing for the caller.
    pub fn run(self, db: &Path) -> Outcome<Links> {
        let registry = Registry::local(db)?;
        let change = match self {
            Self::List => Change::Listed,
            Self::Stop(link) => {
                registry.stop(&link)?;
                Change::Stopped
            }
            Self::Run(link, approval) => {
                let status = registry.run(&link, approval.as_deref())?;
                Change::Ran(Box::new(link), status)
            }
        };
        Ok(Links {
            change,
            links: registry.list(),
        })
    }
}

/// Path error for the selected export dialect.
pub fn path_label(format: Format) -> &'static str {
    match format {
        Format::CslJson => "quarto-path",
        Format::BibLaTex | Format::BibTex => "quarto-bib-path",
    }
}

fn destination(path: &Path, format: Format) -> Result<PathBuf, &'static str> {
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(format.extension()))
    {
        return Err(path_label(format));
    }
    match path.symlink_metadata() {
        Ok(_) => Err("quarto-exists"),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(path.to_owned()),
        Err(_) => Err("quarto-write"),
    }
}
