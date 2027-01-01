//! Confirm source revisions before repairing links or removing unused keys.
use crate::{i18n::style_label as label, services::publishing::projects as store};
use reference_citation::quarto::scan;
use reference_domain::ReferenceId;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

type Outcome<T> = Result<T, &'static str>;
pub(crate) const CHANGED: &str = "project-changed";

#[derive(Default)]
pub(crate) struct Audit {
    pub(crate) positions: usize,
    pub(crate) sites: BTreeMap<String, Vec<String>>,
    pub(crate) missing: BTreeSet<String>,
    pub(crate) keys: Vec<String>,
    pub(crate) stale: BTreeSet<String>,
    pub(crate) complete: bool,
    wildcard: bool,
    plan: store::Repairs,
}

impl Audit {
    pub(crate) fn plan(&self) -> &store::Repairs {
        &self.plan
    }

    pub(crate) fn remove(&mut self, project: &store::Project, key: &str) -> bool {
        if !self.can_remove(key) || !project.keys.iter().any(|k| k == key) {
            return false;
        }
        self.plan.targets.insert(key.to_owned(), None);
        true
    }

    pub(crate) fn clear(&mut self, key: &str) {
        self.plan.targets.remove(key);
    }

    pub(crate) fn from_record(
        project: &store::Project,
        source: (PathBuf, String),
        entries: Vec<(String, Option<ReferenceId>)>,
    ) -> Self {
        let mut audit = Audit {
            complete: true,
            wildcard: true,
            ..Audit::default()
        };
        audit.plan.inputs.push(source);
        for (key, candidate) in entries {
            if let Some(id) = candidate {
                if !project
                    .keys
                    .iter()
                    .zip(&project.ids)
                    .any(|(k, n)| k == &key && *n == id)
                {
                    audit.plan.targets.insert(key.clone(), Some(id));
                    if !project.keys.contains(&key) {
                        audit.missing.insert(key);
                    }
                }
            } else {
                audit.missing.insert(key);
            }
        }
        audit.reorder(project);
        audit
    }

    pub(crate) fn inputs_current(&self) -> bool {
        self.plan
            .inputs
            .iter()
            .all(|(f, d)| store::fingerprint(f).as_ref() == Ok(d))
    }

    pub(crate) fn can_remove(&self, key: &str) -> bool {
        !self.wildcard
            && !self.sites.contains_key(key)
            && (self.complete || self.plan.inputs.is_empty())
    }

    pub(crate) fn quarto(
        &mut self,
        files: &[PathBuf],
        keys: &[String],
        path: &Path,
    ) -> Outcome<()> {
        for file in files {
            let file = file.canonicalize().map_err(|_| CHANGED)?;
            self.plan
                .inputs
                .push((file.clone(), store::fingerprint(&file)?));
        }
        let report = scan::check_project(files, keys, path);
        self.positions = report.positions;
        self.complete =
            report.complete() && report.bibliography == scan::BibliographyStatus::Confirmed;
        self.wildcard = report.all;
        self.missing.extend(report.missing);
        for item in report.occurrences {
            let title = item.file.file_name().unwrap_or_default().to_string_lossy();
            self.sites.entry(item.key).or_default().push(format!(
                "{}{} {}",
                title,
                if item.nocite { " (nocite)" } else { "" },
                item.line
            ));
        }
        if !self.inputs_current() {
            return Err(CHANGED);
        }
        Ok(())
    }

    pub(crate) fn inspect(db: &Path, p: &store::Project, files: &[PathBuf]) -> Outcome<Self> {
        p.verify_output()?;
        p.verify_filter()?;
        let mut audit = Self {
            stale: p.stale_keys(db)?.into_iter().collect(),
            ..Self::default()
        };
        if p.is_manuscript() {
            audit
                .plan
                .inputs
                .push((p.path.clone(), store::fingerprint(&p.path)?));
            let (draft, paragraphs) =
                reference_word_docx::draft::Draft::preview_with(&p.path, &p.syntax)
                    .map_err(|_| "project-document-unsupported")?;
            audit.complete = paragraphs.iter().all(|p| p.issues.is_empty());
            audit.positions = draft.sites().len();
            for (i, para) in paragraphs.iter().enumerate() {
                for (range, n) in &para.sites {
                    let snippet = para
                        .text
                        .get(..range.start)
                        .ok_or(CHANGED)?
                        .chars()
                        .rev()
                        .take(16)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect::<String>();
                    for key in &draft.sites().get(*n).ok_or(CHANGED)?.keys {
                        audit.sites.entry(key.clone()).or_default().push(format!(
                            "{} {}  {}{}",
                            label("project-syntax-paragraph"),
                            i + 1,
                            snippet,
                            draft.sites()[*n].text
                        ));
                        if !p.keys.contains(key) {
                            audit.missing.insert(key.clone());
                        }
                    }
                }
            }
        } else if !files.is_empty() {
            audit.quarto(files, &p.all_keys(), &p.path)?;
        }
        if !audit.inputs_current() {
            return Err(CHANGED);
        }
        audit.reorder(p);
        Ok(audit)
    }

    pub(crate) fn choose(&mut self, key: &str, id: ReferenceId) {
        self.plan.targets.insert(key.to_owned(), Some(id));
    }

    pub(crate) fn unresolved(&self) -> usize {
        self.stale
            .union(&self.missing)
            .filter(|key| !self.plan.targets.contains_key(*key))
            .count()
    }

    fn reorder(&mut self, p: &store::Project) {
        self.keys = self
            .stale
            .union(&self.missing)
            .cloned()
            .chain(
                p.keys
                    .iter()
                    .filter(|k| !self.stale.contains(*k) && !self.missing.contains(*k))
                    .cloned(),
            )
            .collect();
    }
}

// A successful write must not be reported as failed if the following
// read-only inspection cannot be completed.
pub(crate) fn recheck(db: &Path, project: &store::Project, files: &[PathBuf]) -> &'static str {
    match Audit::inspect(db, project, files) {
        Ok(audit) if audit.unresolved() == 0 && audit.complete => "repair36-checked",
        Ok(audit) if audit.unresolved() == 0 && audit.plan.inputs.is_empty() => {
            "repair36-registration"
        }
        _ => "repair36-incomplete",
    }
}
