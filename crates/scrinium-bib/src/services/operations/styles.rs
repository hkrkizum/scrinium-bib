//! Style trial, catalog maintenance and immutable citation output.
pub(crate) mod feed;
pub(crate) mod manuscript;
pub(crate) mod model;
use self::model::{document, format, samples};
use crate::{config, i18n::label};
use reference_citation::{
    Error, Rendered, Result,
    catalog::{Catalog, ImportPlan},
    output::Document,
};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Source {
    #[default]
    All,
    Favorites,
    Recent,
    Builtin,
    Personal,
}

// None selects everything. An empty string matches missing metadata.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Filters {
    pub(crate) source: Source,
    pub(crate) format: Option<String>,
    pub(crate) subject: Option<String>,
    pub(crate) language: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Output {
    Citation,
    Bibliography,
}

pub(crate) fn invalid(key: &'static str) -> Error {
    Error::Invalid(label(key).to_owned())
}

/// Test every staged style and affected child, including non-selected siblings.
pub(crate) fn trial(plan: &ImportPlan) -> Result<()> {
    let records = samples(None)?;
    let mut tested = BTreeSet::new();
    for change in &plan.changes {
        for id in std::iter::once(&change.next.id).chain(&change.children) {
            if !tested.insert(id) {
                continue;
            }
            let resolved = plan.resolve(id)?;
            let check = || -> Result<()> {
                let rendered = format(&resolved.xml, "", &records, &[])?;
                document(&rendered, Output::Citation)?;
                document(&rendered, Output::Bibliography)?;
                Ok(())
            };
            check().map_err(|err| {
                Error::Invalid(format!(
                    "{} {} ({err})",
                    label("csl-failed-trial"),
                    resolved.info.title
                ))
            })?;
        }
    }
    Ok(())
}

pub(crate) fn can_delete(catalog: &Catalog, id: &str, default: &str) -> Result<()> {
    if catalog.get(id).is_none_or(|s| s.builtin) {
        return Err(invalid("csl-delete-builtin"));
    }
    if id == default {
        return Err(invalid("csl-delete-default"));
    }
    if let Some(child) = catalog
        .styles()
        .iter()
        .find(|s| s.parent.as_deref() == Some(id))
    {
        return Err(Error::Invalid(format!(
            "{} {}",
            label("csl-delete-parent"),
            child.title
        )));
    }
    Ok(())
}

pub(crate) enum Job {
    Stage(Vec<PathBuf>),
    Rollback(String),
    Confirm(Box<ImportPlan>, usize),
    Duplicate(String),
    Delete(PathBuf, String),
    Export(PathBuf),
    Save(PathBuf, Output, Format, Rendered, bool),
}

pub(crate) enum Done {
    Review(Box<ImportPlan>),
    Select(String, &'static str),
    Message(String),
    Saved(String, Vec<String>, Option<PathBuf>),
}

impl Job {
    pub(crate) fn run(self, catalog: &mut Catalog, id: &str) -> Result<Done> {
        let staged = match self {
            Self::Stage(files) => catalog.stage(&files)?,
            Self::Rollback(revision) => catalog.stage_rollback(id, &revision)?,
            Self::Confirm(plan, index) => {
                let selected = plan
                    .changes
                    .get(index)
                    .ok_or_else(|| invalid("csl-no-result"))?
                    .next
                    .id
                    .clone();
                catalog.apply(*plan, true)?;
                return Ok(Done::Select(selected, "csl-applied"));
            }
            Self::Duplicate(title) => {
                let copy = catalog.duplicate(id, &title)?;
                return Ok(Done::Select(copy.id, "csl-duplicate-ok"));
            }
            Self::Delete(db, default) => {
                let latest = config::library(&db)?.style_id;
                can_delete(catalog, id, &latest)?;
                catalog.delete(id, &[default, latest.clone()])?;
                return Ok(Done::Select(latest, "csl-delete-ok"));
            }
            Self::Export(folder) => {
                let file = catalog.export(id, &folder)?;
                return Ok(Done::Message(format!(
                    "{} {}",
                    label("csl-export-ok"),
                    file.display()
                )));
            }
            Self::Save(path, output, format, result, remember) => {
                return format.save(path, output, &result, remember.then_some(id));
            }
        };
        if staged.changes.is_empty() {
            return Ok(Done::Message(label("csl-import-none").to_owned()));
        }
        trial(&staged)?;
        Ok(Done::Review(Box::new(staged)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Text,
    Html,
    Rtf,
    Print,
}

impl Format {
    pub(crate) fn name(self, output: Output) -> &'static str {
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

    pub(crate) fn path(self, mut path: PathBuf) -> Result<PathBuf> {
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

    pub(crate) fn save(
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
