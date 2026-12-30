//! A manuscript project authorizes lookup by its own published keys, never by a
//! free-form search of the current library or by a path embedded in the document.
use super::{Preview, Result, comparison, label, message, prepare, reading::Reading};
use crate::styles::projects::{self, Project};
use reference_citation::quarto;
use reference_storage::SqliteStore;
use reference_word::protocol::Work;
use reference_word_docx::draft::{Draft, Syntax};
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
};

/// Keep an open panel attached to the same project after a destination switch.
#[derive(Clone)]
pub(crate) struct Target {
    db: PathBuf,
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    identity: String,
}

impl Target {
    pub(crate) fn new(db: PathBuf, project: Project) -> Option<Self> {
        project.is_manuscript().then_some(())?;
        Some(Self {
            db,
            name: project.name,
            path: project.path,
            identity: project.word_identity?,
        })
    }

    pub(crate) fn database(&self) -> &Path {
        &self.db
    }

    pub(crate) fn current(&self) -> Result<Project> {
        let project = projects::load(&self.db)
            .map_err(|_| label("project-unavailable"))?
            .projects
            .into_iter()
            .find(|p| {
                p.is_manuscript()
                    && p.path == self.path
                    && p.name == self.name
                    && p.word_identity.as_ref() == Some(&self.identity)
            })
            .ok_or(label("project-unavailable"))?;
        project
            .verify_output()
            .map_err(|_| label("project-unavailable"))?;
        Ok(project)
    }

    fn resolve(&self, project: &Project, keys: &BTreeSet<String>) -> Result<HashMap<String, Work>> {
        let err = label("project-unavailable");
        if SqliteStore::word_identity(&self.db).map_err(|_| err)? != self.identity {
            return Err(err);
        }
        let selected = project
            .keys
            .iter()
            .zip(&project.ids)
            .filter(|(key, _)| keys.contains(*key))
            .map(|(key, id)| (*id, key))
            .collect::<HashMap<_, _>>();
        let ids = selected.keys().copied().collect::<Vec<_>>();
        let mut works = HashMap::new();
        if !ids.is_empty() {
            for reference in SqliteStore::read_available(&self.db, &ids).map_err(|_| err)? {
                let key = selected.get(&reference.id).ok_or(err)?;
                if quarto::citation_key(reference.citation_key.as_str()) != key.as_str() {
                    return Err(label("draft-renamed"));
                }
                let work = Work::new(&self.identity, &reference)
                    .map_err(|_| label("draft-unsupported"))?;
                works.insert(key.to_string(), work);
            }
        }
        Ok(works)
    }

    pub(crate) fn inspect(&self, project: Project, style: &str, locale: &str) -> Result<Preview> {
        let (draft, paragraphs) =
            Draft::preview_with(&self.path, &project.syntax).map_err(message)?;
        let keys = draft
            .sites()
            .iter()
            .flat_map(|s| s.keys.iter().cloned())
            .collect::<BTreeSet<_>>();
        let works = self.resolve(&project, &keys)?;
        let ids = project
            .keys
            .iter()
            .zip(&project.ids)
            .filter(|(k, _)| works.contains_key(*k))
            .map(|(k, id)| (k.as_str(), *id))
            .collect::<HashMap<_, _>>();
        let missing = keys
            .iter()
            .filter(|k| !works.contains_key(*k))
            .collect::<Vec<_>>();
        let unused = project
            .keys
            .iter()
            .filter(|k| !keys.contains(*k))
            .collect::<Vec<_>>();
        let mut summary = format!(
            "{} {}    {} {}",
            label("unknown"),
            missing.len(),
            label("unused"),
            unused.len()
        );
        let unused_names = list(&project.syntax, &unused)?;
        let issues = paragraphs.iter().map(|p| p.issues.len()).sum::<usize>();
        if issues > 0 {
            summary.push_str(&format!("    {} {issues}", label("marker-error")));
        }
        if keys.is_empty() || !missing.is_empty() || issues > 0 {
            let mut after = if issues > 0 && missing.is_empty() {
                label("marker-help").to_owned()
            } else if keys.is_empty() {
                label("draft-empty").to_owned()
            } else {
                format!(
                    "{}\n{}\n\n{}",
                    label("unknown"),
                    list(&project.syntax, &missing)?,
                    label("resolve-help")
                )
            };
            if !unused.is_empty() {
                after.push_str(&format!("\n\n{}\n{unused_names}", label("unused")));
            }
            return Ok(Preview {
                reading: Some(Reading::new(paragraphs, draft.sites(), &ids, None)),
                before: comparison(draft.sites().iter().map(|s| s.text.clone()), String::new()),
                after,
                counts: (draft.sites().len(), works.len()),
                report: summary,
                allowed: vec![],
                doc: None,
                original: Some(draft.proof()),
                layout: None,
                recovery: None,
                draft: true,
            });
        }
        let sites = draft.sites().to_vec();
        let original = draft.proof();
        let doc = draft.bind(&works).map_err(message)?;
        let binding = Binding {
            target: self.clone(),
            project: project.clone(),
            works,
        };
        let mut preview = prepare(doc, style, locale, Some(binding))?;
        if preview.layout.is_none() {
            preview.original = Some(original);
        }
        preview.reading = Some(Reading::new(
            paragraphs,
            &sites,
            &ids,
            preview.layout.as_ref().map(|layout| &layout.rendered),
        ));
        let mut lines = vec![summary];
        if !unused_names.is_empty() {
            lines.push(unused_names);
        }
        lines.push(preview.report);
        preview.report = lines.join("\n");
        Ok(preview)
    }
}

fn list(syntax: &Syntax, keys: &[&String]) -> Result<String> {
    let mut names = keys
        .iter()
        .take(50)
        .map(|&s| {
            syntax
                .format(std::slice::from_ref(s), None)
                .map_err(message)
        })
        .collect::<Result<Vec<_>>>()?;
    if names.len() < keys.len() {
        names.push("...".to_owned());
    }
    Ok(names.join("  "))
}

pub(super) struct Binding {
    target: Target,
    project: Project,
    works: HashMap<String, Work>,
}

impl Binding {
    pub(super) fn check(&self) -> Result<()> {
        let keys = self.works.keys().cloned().collect();
        if self.target.current()? != self.project
            || self.target.resolve(&self.project, &keys)? != self.works
        {
            return Err(label("project-changed"));
        }
        Ok(())
    }
}
