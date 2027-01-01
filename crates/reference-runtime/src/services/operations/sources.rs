//! A manuscript project authorizes lookup by its own published keys, never by a
//! free-form search of the current library or by a path embedded in the document.
use super::journals;
use crate::services::publishing::projects::{self, Project};
use crate::services::word_documents::Rendering;
use crate::services::word_documents::{
    Failure, Preview, Result,
    drafts::{Manuscript, Resolution},
};
use reference_storage::SqliteStore;
use reference_word::protocol::Work;
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
};
use std::{sync::Arc, time::SystemTime};

/// Keep an open panel attached to the same project after a destination switch.
#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    db: PathBuf,
    pub name: String,
    pub path: PathBuf,
    identity: String,
    dictionary: PathBuf,
}

fn project_error(error: &'static str) -> Failure {
    if error == projects::BUSY {
        Failure::Label(projects::BUSY)
    } else {
        Failure::Label("project-unavailable")
    }
}

impl Target {
    pub fn new(db: PathBuf, project: Project) -> Option<Self> {
        project.is_manuscript().then_some(())?;
        Some(Self {
            db,
            name: project.name,
            path: project.path,
            identity: project.word_identity?,
            dictionary: journals::path(),
        })
    }

    pub fn database(&self) -> &Path {
        &self.db
    }

    pub fn current(&self) -> Result<Project> {
        let project = projects::published(&self.db)
            .map_err(project_error)?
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

    fn inspect(&self, project: &Project, rendering: Rendering<'_>) -> Result<Preview> {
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
            rendering,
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

use reference_domain::{Reference, ReferenceId};
pub type Key = (String, ReferenceId);

pub fn records(db: &Path, project: &Project, works: &[Key]) -> Option<Vec<Reference>> {
    let identity = SqliteStore::word_identity(db).ok()?;
    if works.is_empty() || project.word_identity.as_ref() != Some(&identity) {
        return None;
    }
    let known = project
        .ids
        .iter()
        .zip(&project.keys)
        .collect::<std::collections::HashSet<_>>();
    if works.iter().any(|(key, id)| !known.contains(&(id, key))) {
        return None;
    }
    let ids = works.iter().map(|(_, id)| *id).collect::<Vec<_>>();
    let found = SqliteStore::read_selection(db, &ids).ok()?;
    for (work, (key, id)) in found.iter().zip(works) {
        if work.id != *id || work.citation_key.publication() != project.source_key(key) {
            return None;
        }
    }
    Some(found)
}

pub type Stamp = (SystemTime, u64);

#[derive(Clone, PartialEq, Eq)]
struct LibraryStamp {
    database: Stamp,
    wal: Option<Stamp>,
    journals: Option<Stamp>,
}

impl LibraryStamp {
    fn read(target: &Target) -> std::result::Result<Self, Failure> {
        let db = target.database();
        let mut wal = db.as_os_str().to_os_string();
        wal.push("-wal");
        let journals = match target.dictionary.symlink_metadata() {
            Ok(meta) if meta.is_file() => Some((
                meta.modified()
                    .map_err(|_| Failure::Label("journal-error"))?,
                meta.len(),
            )),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            _ => return Err(Failure::Label("journal-error")),
        };
        Ok(Self {
            database: stamp(db)?,
            wal: stamp(Path::new(&wal)).ok(),
            journals,
        })
    }
}

// A watcher hint belongs to one source, project and rendering request. Equal
// file metadata alone never permits reusing another project's references.
#[derive(PartialEq, Eq)]
pub(super) struct Inputs {
    pub(super) path: PathBuf,
    pub(super) target: Option<Target>,
    directory: PathBuf,
    style: String,
    revision: String,
    locale: String,
    worker: crate::services::word_pages::WorkerProgram,
}

impl Inputs {
    fn new(path: &Path, target: Option<&Target>, rendering: &Rendering<'_>) -> Self {
        Self {
            path: path.to_owned(),
            target: target.cloned(),
            directory: rendering.directory.clone(),
            style: rendering.style.to_owned(),
            revision: rendering.revision.to_owned(),
            locale: rendering.locale.to_owned(),
            worker: rendering.worker.clone(),
        }
    }
}

/// An opaque refresh hint. Only a reviewed manuscript can authorize a copy.
#[derive(Clone, PartialEq, Eq)]
pub struct Observation {
    pub(super) inputs: Arc<Inputs>,
    pub(super) file: Stamp,
    pub(super) project: Option<Arc<Project>>,
    catalog: Option<Stamp>,
    publication: Option<(PathBuf, Stamp)>,
    library: Option<LibraryStamp>,
}

impl Observation {
    fn read(inputs: Arc<Inputs>, previous: Option<&Self>) -> Result<Self> {
        let file = stamp(&inputs.path)?;
        let target = inputs.target.as_ref();
        let library = target.map(LibraryStamp::read).transpose()?;
        let publication = target
            .map(|t| {
                let file = projects::published_file(t.database()).map_err(project_error)?;
                let metadata = stamp(&file)?;
                Ok::<_, Failure>((file, metadata))
            })
            .transpose()?;
        // The watcher's periodic verification never supplies a previous snapshot.
        let project = if let Some(old) = previous.filter(|old| {
            old.inputs == inputs && old.publication == publication && old.library == library
        }) {
            old.project.clone()
        } else {
            target.map(Target::current).transpose()?.map(Arc::new)
        };
        Ok(Self {
            file,
            catalog: stamp(&inputs.directory.join("catalog.json")).ok(),
            inputs,
            project,
            publication,
            library,
        })
    }
}

/// One headless read attempt. Capture all inputs on both sides of rendering.
/// A watcher hint may skip parsing; it never grants permission to publish.
pub(super) fn inspect_latest(
    path: &Path,
    target: Option<&Target>,
    rendering: Rendering<'_>,
    baseline: Option<&Observation>,
    verify: bool,
    snapshot: Option<&Preview>,
    cancelled: impl Fn() -> bool,
) -> Result<Option<(Observation, Result<Preview>)>> {
    if cancelled() {
        return Ok(None);
    }
    let inputs = Arc::new(Inputs::new(path, target, &rendering));
    let before = Observation::read(inputs.clone(), if verify { None } else { baseline })?;
    if Some(&before) == baseline && (!verify || snapshot.is_some_and(Preview::source_current)) {
        return Ok(None);
    }
    if cancelled() {
        return Ok(None);
    }
    let loaded = if let Some((target, project)) = target.zip(before.project.as_deref()) {
        target.inspect(project, rendering)
    } else {
        crate::services::word_documents::inspect(path, rendering)
    };
    if cancelled() {
        return Ok(None);
    }
    if Observation::read(inputs, None)? != before {
        return Err(Failure::Document(reference_word_docx::Error::Changed));
    }
    Ok(Some((before, loaded)))
}

pub fn stamp(path: &Path) -> std::result::Result<Stamp, Failure> {
    let meta = path.symlink_metadata().map_err(|_| Failure::Missing)?;
    if !meta.is_file() {
        return Err(Failure::Label("invalid"));
    }
    Ok((meta.modified().map_err(|_| Failure::Missing)?, meta.len()))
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
        crate::services::research::samples::seed(&db)?;
        let [alpha, _] = crate::services::research::samples::keys(&db)?;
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
        crate::services::research::samples::seed(&db)?;
        let [alpha, _] = crate::services::research::samples::keys(&db)?;
        let project: Project = serde_json::from_value(serde_json::json!({
            "name":"Test", "format":"word", "syntax":"standard", "path":folder.path().join("paper.docx"),
            "word_identity":SqliteStore::bind_word(&db)?, "digest":"",
            "ids":[1], "keys":[alpha]
        }))?;
        let mut target = Target::new(db.clone(), project.clone()).ok_or("project")?;
        target.dictionary = folder.path().join("journals.toml");
        let observe = || super::LibraryStamp::read(&target).map_err(|_| "observation failed");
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
