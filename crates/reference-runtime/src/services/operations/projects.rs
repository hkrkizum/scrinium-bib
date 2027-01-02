//! Project enrollment, manuscript checks and approval of reviewed changes.
use super::repair;
use crate::services::publishing::{Outcome, projects as store};
use reference_citation::quarto::{Format, scan};
pub use reference_word_docx::draft::Syntax;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

pub mod impact;
#[cfg(test)]
mod tests;

/// An explicit project registration request.
pub enum Registration {
    /// Create a new bibliography.
    New(Format),
    /// Find a bibliography, inspect it, or adopt the exact approved seed.
    Existing(Format, Option<store::Seed>),
    /// Bind a saved manuscript without modifying its contents.
    Manuscript(Syntax),
}

/// A successful registration, or the next decision needed from the caller.
pub enum Decision {
    /// Review changes to how the document is interpreted.
    Impact(impact::Impact),
    /// Review the original keys and content before adoption.
    Confirm(store::Seed),
    /// Select one local target. Discovery never authorizes a write.
    Choose(Vec<PathBuf>),
    /// The catalog change was committed.
    Done(store::Catalog),
}

impl Registration {
    /// Advance one step without making an implicit choice on the caller's behalf.
    pub fn run(self, db: &Path, name: &str, path: &Path) -> Outcome<Decision> {
        match self {
            Self::New(format) => store::create(db, name, path, format).map(Decision::Done),
            Self::Manuscript(syntax) => {
                store::create_manuscript_with(db, name, path, syntax).map(Decision::Done)
            }
            Self::Existing(format, Some(seed)) => {
                store::adopt(db, name, path, format, &seed).map(Decision::Done)
            }
            Self::Existing(format, None) => {
                if ["qmd", "yaml", "yml"]
                    .iter()
                    .any(|s| path.extension().is_some_and(|x| x.eq_ignore_ascii_case(s)))
                {
                    return scan::candidates(path)
                        .ok()
                        .filter(|paths| !paths.is_empty())
                        .map(Decision::Choose)
                        .ok_or("project-no-candidates");
                }
                store::inspect(path, format).map(Decision::Confirm)
            }
        }
    }
}

/// Compare markers and bind consent to the original source and both syntaxes.
pub fn change_syntax(
    db: &Path,
    project: &store::Project,
    syntax: Syntax,
    approved: Option<impact::Impact>,
) -> Outcome<Decision> {
    use reference_services::review;
    let result = review::apply(
        syntax != project.syntax,
        approved,
        |i| i.applies_to(&project.path, &project.syntax, &syntax),
        |i| i.verify(),
        || {
            let review = impact::compare(&project.path, &project.syntax, syntax.clone())?;
            Ok((!review.rows.is_empty()).then_some(review))
        },
        || store::set_syntax(db, project, syntax.clone()),
    )?;
    Ok(match result {
        review::Decision::Applied(catalog) => Decision::Done(catalog),
        review::Decision::Review(change) => Decision::Impact(change),
    })
}

/// Review, confirm or configure a particular project revision.
pub enum Action {
    /// Compute changes without modifying the catalog.
    Preview(store::Change),
    /// Apply the exact preview.
    Write(Box<store::Review>),
    /// Change one project option.
    Set(store::Setting),
}

/// Persisted changes remain successful if a subsequent inspection fails.
pub enum Update {
    /// A proposed change awaiting confirmation.
    Review(Box<store::Review>),
    /// The committed catalog and optional repair status.
    Saved(store::Catalog, Option<&'static str>),
}

impl Action {
    /// Run one project operation, including any read-only repair verification.
    pub fn run(self, db: &Path, p: &store::Project) -> Outcome<Update> {
        match self {
            Self::Preview(change) => store::preview(db, p, change)
                .map(Box::new)
                .map(Update::Review),
            Self::Write(review) => {
                if review.before() != p {
                    return Err(repair::CHANGED);
                }
                let catalog = store::apply(db, &review)?;
                let status = review.repair_inputs().map(|files| {
                    catalog
                        .projects
                        .iter()
                        .find(|entry| entry.name == p.name)
                        .map_or("repair36-incomplete", |entry| {
                            repair::recheck(db, entry, &files)
                        })
                });
                Ok(Update::Saved(catalog, status))
            }
            Self::Set(setting) => {
                store::configure(db, p, setting).map(|catalog| Update::Saved(catalog, None))
            }
        }
    }
}

fn current(db: &Path, project: &store::Project) -> Outcome<()> {
    if !store::load(db)?.projects.contains(project) {
        return Err(repair::CHANGED);
    }
    Ok(())
}

/// Return citation text only for a current registered project key.
pub fn registered_citation(db: &Path, project: &store::Project, key: String) -> Outcome<String> {
    current(db, project)?;
    project.verify_registered(db, &key)?;
    project.citation_for(db, &[key], None)
}

/// Scan explicitly selected chapters and optional YAML, then verify that the
/// project and its bibliography still match the reviewed revision.
pub fn check(db: &Path, project: &store::Project, selection: &str) -> Outcome<scan::Report> {
    let root = project.path.parent().unwrap_or(Path::new("."));
    let files = paths(root, selection).ok_or("manuscript-invalid")?;
    let report = scan::check_project(&files, &project.all_keys(), &project.path);
    current(db, project)?;
    project.verify_output()?;
    Ok(report)
}

fn paths(root: &Path, value: &str) -> Option<Vec<PathBuf>> {
    let mut chapters = false;
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for line in value.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if line.contains(char::is_control) {
            return None;
        }
        let path = root.join(line);
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "qmd" => chapters = true,
            "yml" | "yaml" => {}
            _ => return None,
        }
        if seen.insert(path.clone()) {
            result.push(path);
        }
    }
    chapters.then_some(result)
}

/// Accept a structured locator or normalize a numeric page or range.
pub fn page_locator(page: &str) -> Option<String> {
    let page = page.trim();
    if reference_word_docx::draft::valid_locator(page) {
        return Some(page.to_string());
    }
    let mut pages = page.split(['-', '\u{2013}']);
    let first = pages.next()?.trim().parse::<u32>().ok()?;
    if first == 0 {
        return None;
    }
    let locator = if let Some(last) = pages.next() {
        let last = last.trim().parse::<u32>().ok()?;
        if last < first || pages.next().is_some() {
            return None;
        }
        format!("pp. {first}-{last}")
    } else {
        format!("p. {first}")
    };
    Some(locator)
}
