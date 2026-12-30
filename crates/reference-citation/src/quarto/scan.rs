//! Read-only cross-checks of explicitly selected Quarto sources.
//! This is a conservative source scan, never a renderer or a file watcher.

mod coverage;
mod header;
mod markdown;

pub use self::coverage::Declaration;
use self::coverage::suffix;
use self::limits::{MAX_BYTES, MAX_KEY_BYTES, MAX_REFERENCES};

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
};

mod limits {
    pub(super) const MAX_BYTES: u64 = 16 * 1024 * 1024;
    pub(super) const MAX_REFERENCES: usize = 25_000;
    pub(super) const MAX_KEY_BYTES: usize = 1024;
}

/// True for one complete, bounded source token, including legacy non-ASCII
/// spellings. Only for recording unresolved observations, never publication.
pub fn observed_key(key: &str) -> bool {
    key.len() <= MAX_KEY_BYTES
        && key != "*"
        && matches!(markdown::citation(key), Ok((Some(found), "")) if found == key)
}

#[cfg(test)]
mod tests;

/// Comparison of declared paths with the selected project's output path.
/// No manuscript code is executed and no declared bibliography is opened.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BibliographyStatus {
    /// The caller requested a key-only scan.
    #[default]
    Unchecked,
    /// Every selected chapter points to the one expected bibliography.
    Confirmed,
    /// Missing, conflicting or unsupported declarations, or partial inputs.
    Unresolved,
}

/// One citation in the source or one explicit YAML nocite reference.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Occurrence {
    /// Literal key as spelled in the source.
    pub key: String,
    /// Selected source file containing this reference.
    pub file: PathBuf,
    /// One-based line, including YAML front matter and blank lines.
    pub line: usize,
    /// A forced bibliography inclusion, separate from in-text citations.
    pub nocite: bool,
    /// One-based citation group across selected files, absent for nocite.
    pub position: Option<usize>,
    /// Recognized page, section or chapter locator, never arbitrary suffix prose.
    pub locator: Option<String>,
}

/// Snapshot of the selected sources only. Never removes bibliography entries.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Report {
    /// All explicit references in file and line order, including repeats.
    pub occurrences: Vec<Occurrence>,
    /// Unique keys used but not registered, in order of first appearance.
    pub missing: Vec<String>,
    /// Project keys absent from the sources. Empty on uncertainty or nocite @*.
    pub uncited: Vec<String>,
    /// Unreadable, unsupported, partially scanned or omitted inputs.
    pub incomplete: Vec<PathBuf>,
    /// First line that interrupted Markdown scanning, when known.
    pub interrupted: HashMap<PathBuf, usize>,
    /// A YAML nocite wildcard requests the entire bibliography.
    pub all: bool,
    /// Count of citation groups, excluding forced bibliography inclusions.
    pub positions: usize,
    /// Whether source declarations refer to the expected project output.
    pub bibliography: BibliographyStatus,
    /// The output path supplied by the project, if checked.
    pub expected: Option<PathBuf>,
    /// Selected sources' bibliography declarations, including mismatches.
    pub declarations: Vec<Declaration>,
    /// Chapters for which the project bibliography cannot be established.
    pub unverified: Vec<PathBuf>,
    scanned: bool,
}

impl Report {
    /// Whether all selected inputs were scanned and at least one was a manuscript.
    pub fn complete(&self) -> bool {
        self.scanned && self.incomplete.is_empty()
    }
}

/// Scan selected sources and compare declared bibliography paths to the
/// project's output. The caller verifies the output file independently.
pub fn check_project(paths: &[PathBuf], keys: &[String], expected: &Path) -> Report {
    inspect(paths, keys, Some(expected))
}

/// Inspect explicit .qmd chapters and optional .yml/.yaml files without executing code.
pub fn check(paths: &[PathBuf], keys: &[String]) -> Report {
    inspect(paths, keys, None)
}

fn inspect(paths: &[PathBuf], keys: &[String], expected: Option<&Path>) -> Report {
    let mut report = Report::default();
    let mut declarations_ok = true;
    let mut seen = HashSet::new();
    let mut coverage = coverage::Coverage::new(paths);
    for path in paths {
        if seen.insert(path) {
            match report.scan_file(path, &mut coverage) {
                Ok(true) => {}
                Ok(false) => report.incomplete.push(path.clone()),
                Err(_) => {
                    declarations_ok = false;
                    report.incomplete.push(path.clone());
                }
            }
        }
    }
    if let Some(expected) = expected {
        report.expected = Some(expected.to_owned());
        report.unverified = coverage.unverified(paths, &report.declarations, expected);
        report.bibliography = if report.scanned
            && declarations_ok
            && coverage.omitted.is_empty()
            && report.unverified.is_empty()
            && report
                .declarations
                .iter()
                .all(|decl| decl.target.as_deref() == Some(expected))
        {
            BibliographyStatus::Confirmed
        } else {
            BibliographyStatus::Unresolved
        };
    }
    report.incomplete.extend(coverage.omitted);
    let registered: HashSet<_> = keys.iter().collect();
    let mut found = HashSet::new();
    for hit in &report.occurrences {
        if found.insert(&hit.key) && !registered.contains(&hit.key) {
            report.missing.push(hit.key.clone());
        }
    }
    if report.complete() && report.bibliography != BibliographyStatus::Unresolved && !report.all {
        report.uncited = keys
            .iter()
            .filter(|k| !found.contains(k))
            .cloned()
            .collect();
    }
    report
}

impl Report {
    // A complete declaration can coexist with a partial Markdown body.
    // A failed header or unreadable file cannot establish either.
    fn scan_file(
        &mut self,
        path: &Path,
        coverage: &mut coverage::Coverage<'_>,
    ) -> io::Result<bool> {
        use self::header::Field;
        let (text, qmd) = read(path)?;
        let mut prose = markdown::Document::default();
        let mut forced = markdown::Document::default();
        let mut certain = true;
        let before = self.occurrences.len();
        let all = self.all;
        let positions = self.positions;
        let declarations = self.declarations.len();
        let mut bib_line = None;
        let body = header::visit(&text, qmd, header::Purpose::Check, |field, line, value| {
            match field {
                Field::Nocite => forced.scan(value, |key, _, _| {
                    self.record(path, line, key, true, false, None)
                })?,
                Field::Prose => prose.scan(value, |key, fresh, locator| {
                    self.record(path, line, key, false, fresh, locator)
                })?,
                Field::Chapter | Field::Settings => {
                    certain &= coverage.declared(path, value, field == Field::Chapter)?;
                }
                Field::Uncertain => certain = false,
                Field::BibliographyStart => {
                    if bib_line.replace(line).is_some() {
                        certain = false;
                    }
                }
                Field::Bibliography => {
                    if self.declarations.len() >= 256 {
                        return Err(ErrorKind::FileTooLarge.into());
                    }
                    self.declarations.push(Declaration {
                        source: path.to_owned(),
                        line,
                        target: local_target(path, value)?,
                    });
                }
            }
            Ok(())
        });
        let body = match body {
            Ok(line) => line,
            Err(error) if qmd && error.kind() == ErrorKind::InvalidData => {
                // Discard a partially decoded header, but preserve evidence
                // after its closing delimiter. Never infer absence from it.
                certain = false;
                self.occurrences.truncate(before);
                self.all = all;
                self.positions = positions;
                self.declarations.truncate(declarations);
                text.lines()
                    .enumerate()
                    .skip(1)
                    .find(|(_, line)| header::end(line))
                    .map(|(i, _)| i + 1)
                    .ok_or(error)?
            }
            Err(error) => return Err(error),
        };
        if let Some(line) = bib_line
            && declarations == self.declarations.len()
        {
            self.declarations.push(Declaration {
                source: path.to_owned(),
                line,
                target: None,
            });
        }
        let mut complete = true;
        if qmd {
            self.scanned = true;
            coverage.inherited(path)?;
            if let Err(interrupted) = markdown::body(&text, body, |line, key, fresh, locator| {
                self.record(path, line, key, false, fresh, locator)
            }) {
                complete = false;
                if let Some(line) = interrupted {
                    self.interrupted.insert(path.to_owned(), line);
                }
            }
        }
        if !certain {
            return Err(ErrorKind::InvalidData.into());
        }
        forced.finish()?;
        prose.finish()?;
        Ok(complete)
    }

    fn record(
        &mut self,
        path: &Path,
        line: usize,
        key: &str,
        nocite: bool,
        fresh: bool,
        locator: Option<String>,
    ) -> io::Result<()> {
        if key == "*" {
            self.all |= nocite;
        } else {
            if self.occurrences.len() >= MAX_REFERENCES || key.len() > MAX_KEY_BYTES {
                return Err(ErrorKind::FileTooLarge.into());
            }
            if fresh {
                self.positions += 1;
            }
            self.occurrences.push(Occurrence {
                key: key.into(),
                file: path.to_owned(),
                line,
                nocite,
                position: (!nocite).then_some(self.positions),
                locator,
            });
        }
        Ok(())
    }
}

/// Suggest local .json and .bib paths declared in front matter or Quarto YAML.
/// Resolves relative names from the selected source, without opening any target.
pub fn candidates(path: &Path) -> io::Result<Vec<PathBuf>> {
    let (text, qmd) = read(path)?;
    let mut paths = Vec::new();
    header::visit(&text, qmd, header::Purpose::Candidates, |_, _, value| {
        if let Some(candidate) = local_target(path, value)? {
            if paths.len() >= 256 {
                return Err(ErrorKind::FileTooLarge.into());
            }
            if !paths.contains(&candidate) {
                paths.push(candidate);
            }
        }
        Ok(())
    })?;
    Ok(paths)
}

// Resolve paths lexically from the selected source. Never canonicalize
// a value supplied by YAML: it may point to a remote or unselected file.
fn local_target(source: &Path, value: &str) -> io::Result<Option<PathBuf>> {
    if value.len() > 4096 {
        return Err(ErrorKind::FileTooLarge.into());
    }
    let local = Path::new(value);
    if value.starts_with("//")
        || value.starts_with(r"\\")
        || value.contains("://")
        || value.contains(char::is_control)
        || value.contains(['?', '*', '{', '}', '[', ']', '$'])
        || !(suffix(local, "bib") || suffix(local, "json"))
    {
        return Ok(None);
    }
    let mut base = source.parent().ok_or(ErrorKind::InvalidInput)?;
    let mut rest = local;
    while let (Some(parent), Ok(tail)) = (base.parent(), rest.strip_prefix("..")) {
        base = parent;
        rest = tail;
    }
    Ok(Some(base.join(rest)))
}

// Never follow include directives, execute code, or open a FIFO as a chapter.
// Bound the read even if the source grows between metadata and open.
fn read(path: &Path) -> io::Result<(String, bool)> {
    let qmd = suffix(path, "qmd");
    if !qmd && !suffix(path, "yml") && !suffix(path, "yaml") {
        return Err(ErrorKind::InvalidInput.into());
    }
    let meta = fs::metadata(path)?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut text = String::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 != meta.len() || text.contains('\0') {
        return Err(ErrorKind::InvalidData.into());
    }
    if text.starts_with('\u{feff}') {
        text.drain(..3);
    }
    Ok((text, qmd))
}
