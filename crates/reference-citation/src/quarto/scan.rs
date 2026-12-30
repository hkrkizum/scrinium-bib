//! Read-only cross-checks of explicitly selected Quarto sources.
//! This is a conservative source scan, never a renderer or a file watcher.

mod coverage;
mod header;
mod markdown;

use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
};

const MAX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_REFERENCES: usize = 25_000;

#[cfg(test)]
mod tests;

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
    /// A YAML nocite wildcard requests the entire bibliography.
    pub all: bool,
    scanned: bool,
}

impl Report {
    /// Whether all selected inputs were scanned and at least one was a manuscript.
    pub fn complete(&self) -> bool {
        self.scanned && self.incomplete.is_empty()
    }
}

/// Inspect explicit .qmd chapters and optional .yml/.yaml files without executing code.
pub fn check(paths: &[PathBuf], keys: &[String]) -> Report {
    let mut report = Report::default();
    let mut seen = HashSet::new();
    let mut coverage = coverage::Coverage::new(paths);
    for path in paths {
        if seen.insert(path) && report.scan_file(path, &mut coverage).is_err() {
            report.incomplete.push(path.clone());
        }
    }
    report.incomplete.extend(coverage.omitted);
    let registered: HashSet<_> = keys.iter().collect();
    let mut found = HashSet::new();
    for hit in &report.occurrences {
        if found.insert(&hit.key) && !registered.contains(&hit.key) {
            report.missing.push(hit.key.clone());
        }
    }
    if report.complete() && !report.all {
        report.uncited = keys
            .iter()
            .filter(|k| !found.contains(k))
            .cloned()
            .collect();
    }
    report
}

impl Report {
    fn scan_file(&mut self, path: &Path, coverage: &mut coverage::Coverage<'_>) -> io::Result<()> {
        use self::header::Field;
        let (text, qmd) = read(path)?;
        let mut prose = markdown::Document::default();
        let mut forced = markdown::Document::default();
        let mut certain = true;
        let before = self.occurrences.len();
        let all = self.all;
        let body = header::visit(&text, qmd, header::Purpose::Check, |field, line, value| {
            match field {
                Field::Nocite => forced.scan(value, |key| self.record(path, line, key, true))?,
                Field::Prose => prose.scan(value, |key| self.record(path, line, key, false))?,
                Field::Chapter | Field::Settings => {
                    certain &= coverage.declared(path, value, field == Field::Chapter)?;
                }
                Field::Uncertain => certain = false,
                Field::Bibliography => {}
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
                text.lines()
                    .enumerate()
                    .skip(1)
                    .find(|(_, line)| header::end(line))
                    .map(|(i, _)| i + 1)
                    .ok_or(error)?
            }
            Err(error) => return Err(error),
        };
        if qmd {
            let mut document = markdown::Document::default();
            for (i, line) in text.lines().enumerate().skip(body) {
                document.scan(line, |key| self.record(path, i + 1, key, false))?;
            }
            self.scanned = true;
            coverage.inherited(path)?;
            document.finish()?;
        }
        if !certain {
            return Err(ErrorKind::InvalidData.into());
        }
        forced.finish()?;
        prose.finish()
    }

    fn record(&mut self, path: &Path, line: usize, key: &str, nocite: bool) -> io::Result<()> {
        if key == "*" {
            self.all |= nocite;
        } else {
            if self.occurrences.len() >= MAX_REFERENCES || key.len() > 1024 {
                return Err(ErrorKind::FileTooLarge.into());
            }
            self.occurrences.push(Occurrence {
                key: key.into(),
                file: path.to_owned(),
                line,
                nocite,
            });
        }
        Ok(())
    }
}

/// Suggest local .json and .bib paths declared in front matter or Quarto YAML.
/// Resolves relative names from the selected source, without opening any target.
pub fn candidates(path: &Path) -> io::Result<Vec<PathBuf>> {
    let (text, qmd) = read(path)?;
    let base = path.parent().ok_or(ErrorKind::InvalidInput)?;
    let mut paths = Vec::new();
    header::visit(&text, qmd, header::Purpose::Candidates, |_, _, value| {
        let local = Path::new(value);
        if !value.starts_with("//")
            && !value.starts_with(r"\\")
            && !value.contains("://")
            && !value.contains(char::is_control)
            && (suffix(local, "bib") || suffix(local, "json"))
        {
            if paths.len() >= 256 || value.len() > 4096 {
                return Err(ErrorKind::FileTooLarge.into());
            }
            let candidate = base.join(local);
            if !paths.contains(&candidate) {
                paths.push(candidate);
            }
        }
        Ok(())
    })?;
    Ok(paths)
}

fn suffix(path: &Path, suffix: &str) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(suffix))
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
