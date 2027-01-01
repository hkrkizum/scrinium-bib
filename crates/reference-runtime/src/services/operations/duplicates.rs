//! Recheck the impact and safety copy before changing a duplicate pair.
use crate::{
    config,
    services::{
        backups,
        committed::{Commit, Indexing},
    },
};
use reference_domain::Reference;
use reference_storage::{
    SqliteStore,
    duplicates::{Merge, Scan, Undo},
    transfer,
};
use reference_storage::{StorageError, duplicates::Pair};
use std::collections::BTreeSet;
#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Again,
    History,
    Identifiers,
    Accessions,
    SkipAccession,
    ApproveAccession,
    Defer,
    Next,
    Toggle,
    Exclude,
    Merge,
    Undo,
}

#[derive(Clone, Default, Eq, PartialEq)]
pub struct Impact {
    pub projects: Option<Vec<(String, String)>>,
    pub lists: Vec<String>,
    pub exports: Option<usize>,
}

fn impact(path: &std::path::Path, pair: &Pair) -> Result<[Impact; 2], StorageError> {
    let catalog = crate::services::publishing::projects::load(path).ok();
    let lists = config::library(path)?.papers;
    let links = crate::services::publishing::tracked_uses(path, pair.works());
    Ok(std::array::from_fn(|index| {
        let id = pair.works()[index].id;
        Impact {
            projects: catalog.as_ref().map(|items| {
                items
                    .projects
                    .iter()
                    .flat_map(|p| {
                        p.ids
                            .iter()
                            .zip(&p.keys)
                            .filter(move |(member, _)| **member == id)
                            .map(|(_, key)| (p.name.clone(), key.clone()))
                    })
                    .collect()
            }),
            lists: lists
                .iter()
                .filter(|(_, p)| p.entries.iter().any(|e| e.id == id.0))
                .map(|(name, _)| name.clone())
                .collect(),
            exports: links.map(|counts| counts[index]),
        }
    }))
}

impl Action {
    pub fn writes(self) -> bool {
        matches!(self, Self::Merge | Self::Undo | Self::ApproveAccession)
    }
}

/// Only the immutable data needed to compare candidates leaves this service.
pub struct Comparison<'a> {
    pub works: &'a [Reference; 2],
    pub counts: [(usize, usize); 2],
    pub preview: Option<reference_domain::Bibliography>,
    pub doi: bool,
    pub pmid: bool,
    pub title_year: bool,
    pub conflict: bool,
}

pub struct Accession<'a> {
    pub work: &'a Reference,
    pub raw: &'a str,
    pub pmid: &'a str,
    pub duplicate: bool,
}

pub struct Event {
    pub donor_key: String,
    pub survivor_key: String,
    pub attached: usize,
    pub created: String,
    pub undone: bool,
    pub active: bool,
}

impl From<Merge> for Event {
    fn from(event: Merge) -> Self {
        Self {
            donor_key: event.donor_key,
            survivor_key: event.survivor_key,
            attached: event.attached,
            created: event.created,
            undone: event.undone,
            active: event.active,
        }
    }
}

#[derive(Default)]
pub struct Review {
    // Candidates, exclusion settings and undo all belong to one physical file.
    owner: Option<(std::path::PathBuf, reference_storage::LibraryFile)>,
    pub committed: bool,
    scan: Option<Scan>,
    pair: Option<Pair>,
    undo: Option<Undo>,
    pub keeper: Option<usize>,
    pub show_all: bool,
    pub ignored: bool,
    pub identifiers: bool,
    pub accessions: bool,
    accession: Option<transfer::Accession>,
    pub history: Option<Vec<Event>>,
    pub impact: [Impact; 2],
    pub repairs: Vec<(String, String)>,
}
impl Review {
    pub fn can_undo(&self) -> bool {
        self.undo.is_some()
    }

    pub fn group_len(&self) -> Option<usize> {
        self.scan.as_ref().map(Scan::group_len)
    }

    pub fn accession(&self) -> Option<Accession<'_>> {
        let candidate = self.accession.as_ref()?;
        Some(Accession {
            work: candidate.reference(),
            raw: candidate.raw(),
            pmid: candidate.pmid(),
            duplicate: candidate.duplicate(),
        })
    }

    pub fn pair(&self) -> Option<Comparison<'_>> {
        let pair = self.pair.as_ref()?;
        let evidence = pair.evidence();
        Some(Comparison {
            works: pair.works(),
            counts: pair.counts(),
            preview: self
                .keeper
                .and_then(|i| pair.works().get(i))
                .and_then(|work| pair.combined(work.id)),
            doi: evidence.doi,
            pmid: evidence.pmid,
            title_year: evidence.title_year,
            conflict: evidence.conflict,
        })
    }

    pub fn perform(
        &mut self,
        path: &std::path::Path,
        action: Action,
    ) -> Result<&'static str, &'static str> {
        self.perform_with_indexing(path, action, &Indexing::default())
    }

    /// Publish committed merges and repairs using the caller's worker context.
    pub fn perform_with_indexing(
        &mut self,
        path: &std::path::Path,
        action: Action,
        indexing: &Indexing,
    ) -> Result<&'static str, &'static str> {
        let result = self.apply(path, action).map_err(|error| {
            self.keeper = None;
            match error {
                StorageError::ResearchMembership => "enrolled",
                _ if action.writes() => "changed",
                _ => "failure",
            }
        });
        if self.committed {
            Commit::Merged.announce_with_indexing(path, indexing);
        }
        result
    }

    fn apply(
        &mut self,
        path: &std::path::Path,
        action: Action,
    ) -> Result<&'static str, StorageError> {
        self.committed = false;
        let file = reference_storage::LibraryFile::capture(path)?;
        let changed = || StorageError::InvalidField("changed review library");
        if self
            .owner
            .as_ref()
            .is_some_and(|(db, id)| db != path || id != &file)
        {
            return Err(changed());
        }
        let mut store = SqliteStore::open_existing(path)?;
        if reference_storage::LibraryFile::capture(path)? != file {
            return Err(changed());
        }
        self.owner.get_or_insert_with(|| (path.to_owned(), file));
        let no_pair = StorageError::InvalidField("no duplicate candidate");
        let mut message = "";
        self.history = None;
        self.accessions = matches!(
            action,
            Action::Accessions | Action::ApproveAccession | Action::SkipAccession
        );
        match action {
            Action::Accessions | Action::ApproveAccession | Action::SkipAccession => {
                self.keeper = None;
                self.pair = None;
                self.scan = None;
                let after = if action == Action::Accessions {
                    None
                } else {
                    let candidate = self.accession.as_ref().ok_or(no_pair)?;
                    if action == Action::ApproveAccession {
                        candidate.approve(path)?;
                        self.committed = true;
                        message = "accession-saved";
                    }
                    Some(candidate.reference().id)
                };
                self.accession = None;
                self.accession =
                    match transfer::next_accession(path, after, reference_import::parse) {
                        Ok(next) => next,
                        Err(_) if action == Action::ApproveAccession => {
                            return Ok("accession-saved-error");
                        }
                        Err(error) => return Err(error),
                    };
                return Ok(message);
            }
            Action::History => {
                self.history = Some(
                    store
                        .duplicate_history()?
                        .into_iter()
                        .map(Event::from)
                        .collect(),
                );
                self.keeper = None;
                return Ok("");
            }
            Action::Identifiers => {
                self.identifiers = !self.identifiers;
                self.scan = None;
            }
            Action::Defer => self.scan.as_mut().ok_or(no_pair)?.defer_group(),
            Action::Merge => {
                let pair = self.pair.as_ref().ok_or(no_pair)?;
                let keeper = self
                    .keeper
                    .filter(|i| *i < 2)
                    .ok_or(StorageError::InvalidField("no survivor"))?;
                let id = pair.works()[keeper].id;
                if backups::before_change(path).is_err() {
                    self.keeper = None;
                    return Ok("backup-failed");
                }
                if impact(path, pair)? != self.impact {
                    self.scan = None;
                    self.pair = None;
                    self.keeper = None;
                    return Ok("impact-changed");
                }
                self.undo = Some(store.merge_duplicate(pair, id)?);
                self.committed = true;
                self.repairs = self.impact[1 - keeper].projects.clone().unwrap_or_default();
                message = "saved";
                self.scan = None;
            }
            Action::Undo => {
                let undo = self.undo.as_ref().ok_or(no_pair)?;
                store.undo_duplicate_merge(undo)?;
                self.committed = true;
                self.undo = None;
                self.repairs.clear();
                message = "undone";
                self.scan = None;
            }
            Action::Exclude => {
                let id = self.pair.as_ref().ok_or(no_pair)?.signature();
                config::update_library(path, |lib| {
                    if self.ignored {
                        lib.duplicate_exclusions.remove(&id);
                    } else {
                        lib.duplicate_exclusions.insert(id);
                    }
                    Ok(())
                })?;
            }
            Action::Again => self.scan = None,
            Action::Next => {}
            Action::Toggle => {
                self.show_all = !self.show_all;
                self.scan = None;
            }
        }
        self.pair = None;
        self.keeper = None;
        if let Err(err) = self.refresh(path, &mut store) {
            // A committed change must not be reported as failed if only
            // reading the following candidate failed.
            self.scan = None;
            return match action {
                Action::Merge => Ok("saved-rescan"),
                Action::Undo => Ok("undone-rescan"),
                Action::Exclude => Ok("excluded-rescan"),
                _ => Err(err),
            };
        }
        Ok(message)
    }

    fn refresh(
        &mut self,
        path: &std::path::Path,
        store: &mut SqliteStore,
    ) -> Result<(), StorageError> {
        let excluded = config::library(path)?.duplicate_exclusions;
        if self.scan.is_none() {
            self.scan = Some(if self.identifiers {
                store.duplicate_identifiers()?
            } else {
                store.duplicate_scan()?
            });
        }
        let empty = BTreeSet::new();
        if let Some(scan) = self.scan.as_mut() {
            self.pair = scan.next_pair(store, if self.show_all { &empty } else { &excluded })?;
        }
        if let Some(pair) = self.pair.take() {
            self.impact = impact(path, &pair)?;
            self.pair = Some(pair);
        }
        self.ignored = self
            .pair
            .as_ref()
            .is_some_and(|p| excluded.contains(&p.signature()));
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use reference_application::ReferenceStore;
    use reference_domain::{Bibliography, CitationKey, ReferenceKind};

    #[test]
    fn review_cannot_merge_or_undo_in_a_copy_or_replaced_database()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let a = dir.path().join("a.sqlite3");
        let b = dir.path().join("b.sqlite3");
        let mut store = SqliteStore::open(&a)?;
        let work = &crate::services::samples::samples(None)?[0].bibliography;
        for key in ["one", "two"] {
            store.insert(&CitationKey::new(key).ok_or("invalid key")?, work)?;
        }
        drop(store);
        std::fs::copy(&a, &b)?;
        let mut review = Review::default();
        review.perform(&a, Action::Again)?;
        review.keeper = Some(0);
        assert_eq!(review.perform(&b, Action::Merge), Err("changed"));
        assert_eq!(SqliteStore::open_existing(&b)?.list()?.len(), 2);
        review.keeper = Some(0);
        assert_eq!(review.perform(&a, Action::Merge)?, "saved");
        std::fs::copy(&a, &b)?;
        assert_eq!(review.perform(&b, Action::Undo), Err("changed"));
        assert!(review.can_undo());
        assert_eq!(SqliteStore::open_existing(&b)?.list()?.len(), 1);
        // Recreating a file can immediately reuse the old inode on Linux.
        #[cfg(unix)]
        if a.metadata()?.created().is_ok() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            std::fs::remove_file(&a)?;
            std::fs::copy(&b, &a)?;
            assert_eq!(review.perform(&a, Action::Undo), Err("changed"));
            assert_eq!(SqliteStore::open_existing(&a)?.list()?.len(), 1);
        }
        let old = dir.path().join("old");
        std::fs::rename(&a, &old)?;
        std::fs::copy(&old, &a)?;
        assert_eq!(review.perform(&a, Action::Undo), Err("changed"));
        assert_eq!(SqliteStore::open_existing(&a)?.list()?.len(), 1);
        Ok(())
    }

    #[test]
    fn accession_review_excludes_ris_numbers_after_endnote_abstract_updates()
    -> Result<(), Box<dyn std::error::Error>> {
        use reference_import::Format;
        use reference_storage::transfer::{Field, Selection, Selections};

        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let file = dir.path().join("study");
        let store = SqliteStore::open(&db)?;
        let cancel = std::sync::atomic::AtomicBool::new(false);
        std::fs::write(
            &file,
            "TY  - JOUR\nTI  - Study\nDO  - 10.1000/study\nAN  - 12345\nER  -\n",
        )?;
        let plan = transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            "test",
            None,
        )?;
        transfer::apply(&db, &plan, &[transfer::Action::Insert], &cancel, |_| {})?;
        std::fs::write(
            &file,
            "<record><ref-type>17</ref-type><title>Study</title><doi>10.1000/study</doi><abstract>New</abstract></record>",
        )?;
        let update = transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::EndNoteXml),
            "test",
            None,
        )?;
        transfer::apply_with_fields(
            &db,
            &update,
            &[transfer::Action::Reconcile],
            &Selections::from([(0, Selection::from([Field::Abstract]))]),
            &cancel,
            |_| {},
        )?;
        let mut review = Review::default();
        review.perform(&db, Action::Accessions)?;
        assert!(review.accessions && review.accession.is_none());
        assert!(review.perform(&db, Action::ApproveAccession).is_err());
        let works = store.list()?;
        assert_eq!(works.len(), 1);
        assert_eq!(works[0].bibliography.abstract_text.as_deref(), Some("New"));
        assert_eq!(works[0].bibliography.pmid, None);
        Ok(())
    }

    #[test]
    fn accession_review_is_read_only_until_approved() -> Result<(), Box<dyn std::error::Error>> {
        use reference_application::{EditOutcome, ReferenceEditor};
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let file = dir.path().join("paper.xml");
        let mut store = SqliteStore::open(&db)?;
        std::fs::write(
            &file,
            "<record><ref-type>17</ref-type><title>Study</title><accession-num>\u{ff10}123</accession-num></record>",
        )?;
        let plan = transfer::preview(
            &db,
            &file,
            reference_import::parser(reference_import::Format::EndNoteXml),
            "test",
            None,
        )?;
        transfer::apply(
            &db,
            &plan,
            &[transfer::Action::Insert],
            &std::sync::atomic::AtomicBool::new(false),
            |_| {},
        )?;
        let old = store.list()?.remove(0);
        let mut work = old.bibliography.clone();
        work.pmid = None;
        assert!(matches!(
            store.replace(&old, &work, old.citation_key.label())?,
            EditOutcome::Updated
        ));
        let mut review = Review::default();
        review.perform(&db, Action::Accessions)?;
        assert_eq!(review.accession().map(|a| a.pmid), Some("0123"));
        review.perform(&db, Action::SkipAccession)?;
        assert_eq!(store.list()?[0].bibliography.pmid, None);
        review.perform(&db, Action::Accessions)?;
        review.perform(&db, Action::ApproveAccession)?;
        assert_eq!(store.list()?[0].bibliography.pmid.as_deref(), Some("0123"));
        Ok(())
    }

    #[test]
    fn merge_retains_explicit_project_repair_links_until_undo()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::services::publishing::projects;
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("library.sqlite3");
        crate::services::research::samples::seed(&path)?;
        let mut store = SqliteStore::open_existing(&path)?;
        let work = store.list()?.remove(0);
        let donor = store.insert(
            &CitationKey::new("alias").ok_or("invalid key")?,
            &work.bibliography,
        )?;
        let donor = donor.ok_or("missing donor")?;
        let target = tmp.path().join("paper.json");
        projects::create(
            &path,
            "Paper",
            &target,
            reference_citation::quarto::Format::CslJson,
        )?;
        let published = projects::publish(&path, "Paper", &[donor])?;
        let key = published.catalog.projects[0].keys[0].clone();
        assert!(reference_domain::citation_token(&key).is_some());
        let original = std::fs::read(&target)?;
        let mut review = Review::default();
        review.perform(&path, Action::Again)?;
        let pair = review.pair.as_ref().ok_or("missing pair")?;
        review.keeper = pair.works().iter().position(|r| r.id == work.id);
        assert_eq!(review.perform(&path, Action::Merge)?, "saved");
        assert_eq!(review.repairs, [("Paper".into(), key)]);
        assert_eq!(std::fs::read(&target)?, original);
        review.perform(&path, Action::Undo)?;
        assert!(review.repairs.is_empty());
        Ok(())
    }

    #[test]
    fn duplicate_undo_is_reported_as_committed_if_the_next_scan_fails()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("library.sqlite3");
        let mut store = SqliteStore::open(&path)?;
        let work = Bibliography {
            kind: ReferenceKind::JournalArticle,
            title: "Synthetic paper".into(),
            authors: vec![],
            year: Some(2024),
            container_title: None,
            doi: None,
            pmid: None,
            abstract_text: None,
            metadata: vec![],
        };
        for key in ["one", "two"] {
            store.insert(&CitationKey::new(key).ok_or("invalid key")?, &work)?;
        }
        let mut state = Review::default();
        state.perform(&path, Action::Again)?;
        assert!(state.pair().is_some_and(|p| p.title_year && !p.conflict));
        state.perform(&path, Action::Identifiers)?;
        assert!(state.pair.is_none());
        state.perform(&path, Action::Identifiers)?;
        state.perform(&path, Action::Defer)?;
        assert!(state.pair.is_none());
        state.perform(&path, Action::Again)?;
        state.perform(&path, Action::Exclude)?;
        assert!(state.pair.is_none());
        state.perform(&path, Action::Toggle)?;
        assert!(state.ignored);
        state.perform(&path, Action::Exclude)?;
        state.perform(&path, Action::Again)?;
        assert!(!state.ignored);
        let pair = state.pair.as_ref().ok_or("no candidate")?;
        state.undo = Some(store.merge_duplicate(pair, pair.works()[0].id)?);
        state.perform(&path, Action::History)?;
        assert_eq!(state.history.as_ref().map(Vec::len), Some(1));
        assert!(state.can_undo());
        state.perform(&path, Action::Again)?;
        assert!(state.history.is_none());
        std::fs::write(config::library_path(&path), "broken toml")?;
        assert_eq!(state.perform(&path, Action::Undo)?, "undone-rescan");
        assert!(state.undo.is_none() && state.pair.is_none());
        assert_eq!(store.list()?.len(), 2);
        Ok(())
    }
}
