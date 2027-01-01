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

pub use reference_services::publication::Published;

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
        reference_services::publication::publish(
            source,
            || {
                snapshot::unchanged(db, &self.works)
                    .then_some(())
                    .ok_or("paper-stale")
            },
            || {
                self.export.save(&dest).map_err(|err| match err {
                    reference_citation::Error::Io(ref error)
                        if error.kind() == io::ErrorKind::AlreadyExists =>
                    {
                        "quarto-exists"
                    }
                    _ => "quarto-write",
                })
            },
            |source| Registry::local(db)?.track(&dest, source, &self.works, &self.export),
        )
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

/// Explicit citation commands always use Quarto. The default plain key
/// mode keeps the original Quarto behavior for a multiple selection.
pub fn copy_text(format: &str, keys: &[String], citation: bool) -> Option<String> {
    let first = keys.first()?;
    if !citation && format == "key" && keys.len() == 1 {
        return Some(first.clone());
    }
    let mut seen = std::collections::HashSet::new();
    if keys.iter().any(|key| !seen.insert(key)) {
        return None;
    }
    Some(
        if citation || format == "quarto" || (format == "key" && keys.len() > 1) {
            quarto::citation(keys)
        } else if format == "at" {
            format!("@{}", keys.join("\n@"))
        } else {
            first.clone()
        },
    )
}

/// Use a sibling file in the usual case. Quoted JSON strings are valid YAML
/// scalars even for filenames starting with a YAML directive or containing '#'.
pub fn yaml(path: &Path) -> Option<String> {
    let suffix = path.extension()?;
    if !suffix.eq_ignore_ascii_case("json") && !suffix.eq_ignore_ascii_case("bib") {
        return None;
    }
    let name = path.file_name()?.to_str()?;
    let value = if name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        name.to_string()
    } else {
        serde_json::to_string(name).ok()?
    };
    Some(format!("bibliography: {value}"))
}

/// Include the companion filter for projects that use display labels.
pub fn project_yaml(path: &Path, labeled: bool) -> Option<String> {
    let mut setup = yaml(path)?;
    if labeled {
        setup.push_str("\nfilters: [scrinium.lua]");
    }
    Some(setup)
}

/// Infer the dialect from a recognized extension. Preserve a chosen BibLaTeX dialect.
pub fn detect(path: &Path, format: Format) -> Format {
    match path.extension() {
        Some(ext) if ext.eq_ignore_ascii_case("bib") && format == Format::CslJson => Format::BibTex,
        Some(ext) if ext.eq_ignore_ascii_case("json") => Format::CslJson,
        _ => format,
    }
}

/// Change only a matching suffix when the user changes export dialects.
pub fn suggest_path(path: &Path, old: Format, new: Format) -> PathBuf {
    if old.extension() != new.extension()
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(old.extension()))
    {
        path.with_extension(new.extension())
    } else {
        path.to_owned()
    }
}
