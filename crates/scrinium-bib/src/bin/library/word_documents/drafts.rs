//! A manuscript project authorizes lookup by its own published keys, never by a
//! free-form search of the current library or by a path embedded in the document.
use super::{Preview, Result, comparison, label, message, prepare, reading::Reading};
use crate::styles::{
    journals,
    projects::{self, Project},
};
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
    dictionary: PathBuf,
}

#[derive(Default, PartialEq, Eq)]
struct Resolution {
    works: HashMap<String, Work>,
    conflicts: BTreeSet<String>,
    requested: BTreeSet<String>,
    journal_notes: BTreeSet<String>,
}

impl Target {
    pub(crate) fn new(db: PathBuf, project: Project) -> Option<Self> {
        project.is_manuscript().then_some(())?;
        Some(Self {
            db,
            name: project.name,
            path: project.path,
            identity: project.word_identity?,
            dictionary: journals::path(),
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

    fn resolve(&self, project: &Project, keys: &BTreeSet<String>) -> Result<Resolution> {
        let err = label("project-unavailable");
        if SqliteStore::word_identity(&self.db).map_err(|_| err)? != self.identity {
            return Err(err);
        }
        let selected = project
            .keys
            .iter()
            .zip(&project.ids)
            .filter(|(key, _)| keys.contains(*key))
            .map(|(key, id)| (*id, project.source_key(key)))
            .collect::<HashMap<_, _>>();
        let ids = selected.keys().copied().collect::<Vec<_>>();
        let mut resolved = Resolution {
            requested: keys.clone(),
            ..Resolution::default()
        };
        let mut records = SqliteStore::read_available(&self.db, &ids).map_err(|_| err)?;
        let notes = journals::apply_at(&self.dictionary, &mut records)
            .map_err(|_| label("journal-error"))?;
        for note in notes {
            let key = selected.get(&note.id).ok_or(err)?;
            resolved
                .journal_notes
                .insert(format!("{key}  {}", note.message));
        }
        for reference in records {
            let key = *selected.get(&reference.id).ok_or(err)?;
            if quarto::citation_key(reference.citation_key.as_str()) != key {
                continue;
            }
            let Ok((work, conflict)) = Work::for_review(&self.identity, &reference) else {
                continue;
            };
            if conflict {
                resolved.conflicts.extend(
                    project
                        .keys
                        .iter()
                        .filter(|k| keys.contains(*k) && project.source_key(k) == key)
                        .cloned(),
                );
            }
            resolved.works.insert(key.to_string(), work);
        }
        Ok(resolved)
    }

    pub(crate) fn inspect(&self, project: Project, style: &str, locale: &str) -> Result<Preview> {
        let (draft, paragraphs) =
            Draft::preview_with(&self.path, &project.syntax).map_err(message)?;
        let keys = draft
            .sites()
            .iter()
            .flat_map(|s| s.keys.iter().cloned())
            .collect::<BTreeSet<_>>();
        let resolved = self.resolve(&project, &keys)?;
        let works = &resolved.works;
        let ids = project
            .keys
            .iter()
            .zip(&project.ids)
            .filter(|(k, _)| keys.contains(*k) && works.contains_key(project.source_key(k)))
            .map(|(k, id)| (k.as_str(), *id))
            .collect::<HashMap<_, _>>();
        let missing = keys
            .iter()
            .filter(|k| !ids.contains_key(k.as_str()))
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
        if !resolved.conflicts.is_empty() {
            let conflicts = resolved.conflicts.iter().collect::<Vec<_>>();
            summary.push_str(&format!(
                "\n{}  {}",
                label("doi-conflict"),
                list(&project.syntax, &conflicts)?
            ));
        }
        for note in &resolved.journal_notes {
            summary.push('\n');
            summary.push_str(note);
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
        let doc = draft
            .bind_with_aliases(
                works,
                &project
                    .bindings
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            )
            .map_err(message)?;
        let binding = Binding {
            target: self.clone(),
            project: project.clone(),
            resolved,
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
    resolved: Resolution,
}

impl Binding {
    pub(super) fn check(&self) -> Result<()> {
        if self.target.current()? != self.project
            || self
                .target
                .resolve(&self.project, &self.resolved.requested)?
                != self.resolved
        {
            return Err(label("project-changed"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_application::Library;
    use reference_domain::{MetadataField, ReferenceId};

    #[test]
    fn correcting_only_a_doi_invalidates_the_work_and_flags_a_conflicting_link()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let db = folder.path().join("library.sqlite3");
        crate::document_samples::seed(&db)?;
        let project: Project = serde_json::from_value(serde_json::json!({
            "name":"Test", "format":"word", "syntax":"standard", "path":folder.path().join("paper.docx"),
            "word_identity":SqliteStore::bind_word(&db)?, "digest":"",
            "ids":[1], "keys":["Alpha"]
        }))?;
        let target = Target::new(db.clone(), project.clone()).ok_or("project")?;
        let mut library = Library::new(SqliteStore::open_existing(&db)?);
        let mut edit = |doi: &str| -> std::result::Result<(), Box<dyn std::error::Error>> {
            let old = SqliteStore::read_selection(&db, &[ReferenceId(1)])?.remove(0);
            let mut b = old.bibliography.clone();
            b.doi = Some(doi.into());
            b.metadata = ["https://example.org/article", "https://doi.org/10.1000/old"]
                .map(|url| MetadataField {
                    name: "url".into(),
                    value: url.into(),
                    author: None,
                })
                .into();
            library.edit(&old, &b)?;
            Ok(())
        };
        let mut repaired = project.clone();
        repaired.keys.push("OldKey".into());
        repaired.ids.push(ReferenceId(1));
        repaired.bindings.insert("OldKey".into(), "Alpha".into());
        let legacy = target.resolve(&repaired, &BTreeSet::from(["OldKey".into()]))?;
        assert!(legacy.works.contains_key("Alpha"));
        let keys = BTreeSet::from(["Alpha".into()]);
        edit("10.1000/old")?;
        let before = target.resolve(&project, &keys)?;
        assert!(before.conflicts.is_empty());
        edit("10.1000/new")?;
        let after = target.resolve(&project, &keys)?;
        assert_ne!(before.works, after.works);
        assert_eq!(after.conflicts, keys);
        assert_ne!(label("doi-conflict"), "doi-conflict");
        Ok(())
    }

    #[test]
    fn journal_policy_is_applied_to_drafts_and_rechecked_without_writing_the_library()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let db = folder.path().join("library.sqlite3");
        crate::document_samples::seed(&db)?;
        let project: Project = serde_json::from_value(serde_json::json!({
            "name":"Test", "format":"word", "syntax":"standard", "path":folder.path().join("paper.docx"),
            "word_identity":SqliteStore::bind_word(&db)?, "digest":"",
            "ids":[1], "keys":["Alpha"]
        }))?;
        let mut target = Target::new(db.clone(), project.clone()).ok_or("project")?;
        target.dictionary = folder.path().join("journals.toml");
        let keys = BTreeSet::from(["Alpha".into()]);
        let before = target.resolve(&project, &keys)?;
        std::fs::write(
            &target.dictionary,
            r#"version=1
[dictionary]
variant="nlm"
[[dictionary.entries]]
title="Sample Journal"
issn=""
aliases=""
nlm="Sample J"
iso=""
custom=""
"#,
        )?;
        let after = target.resolve(&project, &keys)?;
        assert_ne!(before.works, after.works);
        let output = after
            .works
            .get("Alpha")
            .ok_or("work")?
            .reference(ReferenceId(1))?;
        assert!(
            output
                .bibliography
                .metadata
                .iter()
                .any(|f| f.name == "journal-abbreviation" && f.value == "Sample J")
        );
        let source = SqliteStore::read_selection(&db, &[ReferenceId(1)])?.remove(0);
        assert!(source.bibliography.metadata.is_empty());
        Ok(())
    }
}
