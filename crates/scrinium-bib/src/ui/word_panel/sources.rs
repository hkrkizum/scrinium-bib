//! A manuscript project authorizes lookup by its own published keys, never by a
//! free-form search of the current library or by a path embedded in the document.
use super::rendering;
use crate::services::publishing::projects::{self, Project};
use crate::services::word_documents::{
    Failure, Preview, Result,
    drafts::{Manuscript, Resolution},
};
use crate::ui::styles::journals;
use reference_storage::SqliteStore;
use reference_word::protocol::Work;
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
    pub(super) dictionary: PathBuf,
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
            .map_err(|_| Failure::Label("project-unavailable"))?
            .projects
            .into_iter()
            .find(|p| {
                p.is_manuscript()
                    && p.path == self.path
                    && p.name == self.name
                    && p.word_identity.as_ref() == Some(&self.identity)
            })
            .ok_or(Failure::Label("project-unavailable"))?;
        project
            .verify_output()
            .map_err(|_| Failure::Label("project-unavailable"))?;
        Ok(project)
    }

    fn resolve(&self, project: &Project, keys: &BTreeSet<String>) -> Result<Resolution> {
        let err = Failure::Label("project-unavailable");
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
            .map_err(|_| Failure::Label("journal-error"))?;
        for note in notes {
            let key = selected.get(&note.id).ok_or(err)?;
            resolved
                .journal_notes
                .insert(format!("{key}  {}", note.message));
        }
        for reference in records {
            let key = *selected.get(&reference.id).ok_or(err)?;
            if reference.citation_key.publication() != key {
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

    pub(crate) fn inspect(&self, project: &Project, style: &str, locale: &str) -> Result<Preview> {
        let input = Manuscript {
            path: &self.path,
            syntax: &project.syntax,
            keys: &project.keys,
            ids: &project.ids,
            aliases: project
                .bindings
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        };
        // The guard outlives this background job. Own the exact project and
        // compare both its settings and resolved works again before publishing.
        let target = self.clone();
        let expected = project.clone();
        input.inspect(
            rendering(style, locale),
            |keys| self.resolve(project, keys),
            move |snapshot| {
                target.current().is_ok_and(|current| current == expected)
                    && target
                        .resolve(&expected, &snapshot.requested)
                        .is_ok_and(|actual| actual == *snapshot)
            },
        )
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
        crate::ui::document_samples::seed(&db)?;
        let [alpha, _] = crate::ui::document_samples::keys(&db)?;
        let project: Project = serde_json::from_value(serde_json::json!({
            "name":"Test", "format":"word", "syntax":"standard", "path":folder.path().join("paper.docx"),
            "word_identity":SqliteStore::bind_word(&db)?, "digest":"",
            "ids":[1], "keys":[alpha]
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
        repaired.bindings.insert("OldKey".into(), alpha.clone());
        let legacy = target.resolve(&repaired, &BTreeSet::from(["OldKey".into()]))?;
        assert!(legacy.works.contains_key(&alpha));
        let keys = BTreeSet::from([alpha]);
        edit("10.1000/old")?;
        let before = target.resolve(&project, &keys)?;
        assert!(before.conflicts.is_empty());
        edit("10.1000/new")?;
        let after = target.resolve(&project, &keys)?;
        assert_ne!(before.works, after.works);
        assert_eq!(after.conflicts, keys);
        assert_ne!(
            crate::services::word_documents::label("doi-conflict"),
            "doi-conflict"
        );
        Ok(())
    }

    #[test]
    fn journal_policy_is_applied_to_drafts_and_rechecked_without_writing_the_library()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let db = folder.path().join("library.sqlite3");
        crate::ui::document_samples::seed(&db)?;
        let [alpha, _] = crate::ui::document_samples::keys(&db)?;
        let project: Project = serde_json::from_value(serde_json::json!({
            "name":"Test", "format":"word", "syntax":"standard", "path":folder.path().join("paper.docx"),
            "word_identity":SqliteStore::bind_word(&db)?, "digest":"",
            "ids":[1], "keys":[alpha]
        }))?;
        let mut target = Target::new(db.clone(), project.clone()).ok_or("project")?;
        target.dictionary = folder.path().join("journals.toml");
        let observe =
            || super::super::LibraryStamp::read(&target).map_err(|_| "observation failed");
        let initial = observe()?;
        let keys = BTreeSet::from([alpha.clone()]);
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
        let created = observe()?;
        assert!(initial != created);
        let after = target.resolve(&project, &keys)?;
        assert_ne!(before.works, after.works);
        let output = after
            .works
            .get(&alpha)
            .ok_or("work")?
            .reference(ReferenceId(1))?;
        assert!(
            output
                .bibliography
                .metadata
                .iter()
                .any(|f| f.name == "journal-abbreviation" && f.value == "Sample J")
        );
        let edited = std::fs::read_to_string(&target.dictionary)?.replace("Sample J", "Sample Rev");
        std::fs::write(&target.dictionary, edited)?;
        let changed = observe()?;
        assert!(created != changed);
        std::fs::remove_file(&target.dictionary)?;
        assert!(changed != observe()?);
        let source = SqliteStore::read_selection(&db, &[ReferenceId(1)])?.remove(0);
        assert!(source.bibliography.metadata.is_empty());
        Ok(())
    }
}
