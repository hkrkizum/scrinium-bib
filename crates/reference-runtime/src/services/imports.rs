//! Preview, approve and execute imports independently of window lifetime.
mod lookup;
mod preview;
mod review;
pub use self::lookup::Lookup;
pub use self::preview::{Preview, PreviewRow};
pub use self::review::{Completion, Counts, Edit, Review};

use crate::{
    config,
    services::committed::{Commit, Indexing},
};
use reference_application::transfer::{Action, Selections, Status, Summary};
use reference_domain::ReferenceId;
pub use reference_import::Format;
use reference_storage::{StorageError, transfer};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

// First option is the default. Only an explicit decision may replace a record.
pub fn choices(status: Status) -> &'static [Action] {
    status.choices()
}

pub fn source_id(file: &Path, name: &str) -> String {
    match name.trim() {
        "" => file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .into(),
        given => given.into(),
    }
}

pub fn may_apply(actions: &[Action], confirmed: bool) -> bool {
    actions.iter().any(|a| *a != Action::Skip) && (confirmed || !changes_existing(actions))
}

pub fn changes_existing(actions: &[Action]) -> bool {
    actions.iter().any(|a| a.writes_existing())
}

/// Editable choices for a single preview. Approval always rechecks the original plan.
#[derive(Default)]
pub struct Decisions {
    actions: Vec<Action>,
    cached: std::cell::OnceCell<Impact>,
}

#[derive(Clone, Copy)]
pub struct Impact {
    pub selected: usize,
    pub conflict: Option<usize>,
    pub updates: usize,
    pub overwrites: bool,
}

impl Decisions {
    pub fn defaults(plan: &Preview) -> Self {
        Self::from_statuses(plan.rows().map(|r| r.status))
    }

    fn from_statuses(rows: impl Iterator<Item = Status>) -> Self {
        Self {
            actions: rows.map(|status| choices(status)[0]).collect(),
            cached: Default::default(),
        }
    }

    pub fn get(&self, index: usize) -> Option<&Action> {
        self.actions.get(index)
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut Action> {
        self.cached.take();
        self.actions.get_mut(index)
    }

    pub fn skip_all(&mut self) {
        self.cached.take();
        self.actions.fill(Action::Skip);
    }

    pub fn snapshot(&self) -> Vec<Action> {
        self.actions.clone()
    }

    pub fn impact(&self, plan: &Preview) -> Impact {
        *self.cached.get_or_init(|| Impact {
            selected: self.actions.iter().filter(|a| **a != Action::Skip).count(),
            conflict: plan.conflicting_targets(&self.actions),
            updates: self.actions.iter().filter(|a| a.writes_existing()).count(),
            overwrites: self.actions.contains(&Action::Update),
        })
    }
}

/// The preview and exact write decisions reviewed together.
pub struct Approved {
    plan: Arc<Preview>,
    actions: Vec<Action>,
    fields: Selections,
}

pub enum Request {
    Lookup(Lookup),
    Preview {
        file: PathBuf,
        format: Format,
        source: String,
        root: Option<PathBuf>,
        resume: Option<i64>,
    },
    Apply(Approved),
    History,
    Original(ReferenceId),
}

pub enum Reply {
    Preview(Arc<Preview>),
    Completed(Summary),
    Cancelled,
    AttachmentChanged(String),
    History(Vec<Summary>),
    Original(ReferenceId, Option<String>),
}

fn import_error(error: StorageError, fallback: &'static str) -> &'static str {
    if error.is_busy() {
        if fallback == "import-write-error" {
            "import-busy"
        } else {
            "database-busy"
        }
    } else if matches!(error, StorageError::ImportTargetChanged) {
        "import-target-changed"
    } else if error.is_stale_import() {
        "import-stale"
    } else {
        fallback
    }
}

impl Request {
    pub fn approved(
        plan: Arc<Preview>,
        actions: Vec<Action>,
        fields: Selections,
        confirmed: bool,
    ) -> Option<Self> {
        if actions.len() != plan.rows().len()
            || !may_apply(&actions, confirmed)
            || plan.conflicting_targets(&actions).is_some()
        {
            return None;
        }
        Some(Self::Apply(Approved {
            plan,
            actions,
            fields,
        }))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn run(
        self,
        db: &Path,
        cancel: &AtomicBool,
        progress: async_channel::Sender<usize>,
    ) -> Result<Reply, &'static str> {
        self.run_with_index(db, cancel, progress, |_| {})
    }

    pub fn submit(
        self,
        db: &Path,
        cancel: &AtomicBool,
        progress: async_channel::Sender<usize>,
    ) -> (Result<Reply, &'static str>, bool) {
        self.submit_with_indexing(db, cancel, progress, &Indexing::default())
    }

    /// Notify and index even partial commits through the caller's worker context.
    pub fn submit_with_indexing(
        self,
        db: &Path,
        cancel: &AtomicBool,
        progress: async_channel::Sender<usize>,
        indexing: &Indexing,
    ) -> (Result<Reply, &'static str>, bool) {
        let mut committed = false;
        let result = self.run_with_index(db, cancel, progress, |batch| {
            committed = true;
            Commit::Import(batch).announce_with_indexing(db, indexing);
        });
        (result, committed)
    }

    fn run_with_index(
        self,
        db: &Path,
        cancel: &AtomicBool,
        progress: async_channel::Sender<usize>,
        schedule: impl FnOnce(i64),
    ) -> Result<Reply, &'static str> {
        match self {
            Self::Lookup(query) => {
                let options = config::library(db).map_err(|_| "preset-unavailable")?;
                query
                    .fetch(db, &options.key_template)
                    .map(|p| Reply::Preview(Arc::new(p)))
            }
            Self::Preview {
                file,
                format,
                source,
                root,
                resume,
            } => {
                let options = config::library(db).map_err(|_| "preset-unavailable")?;
                let plan = transfer::preview_named(
                    db,
                    &file,
                    reference_import::parser(format),
                    &source,
                    root.as_deref(),
                    &options.key_template,
                    &options.pdf_template,
                )
                .map_err(|error| import_error(error, "import-read-error"))?;
                let plan = match resume {
                    None => plan,
                    Some(batch) => plan.resume(batch).map_err(|error| {
                        if error.is_busy() {
                            "database-busy"
                        } else {
                            "recovery36-source-mismatch"
                        }
                    })?,
                };
                Ok(Reply::Preview(Arc::new(Preview(plan))))
            }
            Self::Apply(Approved {
                plan,
                actions,
                fields,
            }) => {
                if plan.0.resumed_from().is_none()
                    && cancel.load(std::sync::atomic::Ordering::Relaxed)
                {
                    return Ok(Reply::Cancelled);
                }
                let count = actions
                    .iter()
                    .filter(|&&action| action != Action::Skip)
                    .count();
                let plan = &plan.0;
                plan.check_destination(db)
                    .map_err(|error| import_error(error, "import-write-error"))?;
                let _operation = crate::services::backups::before_import(db, count)
                    .map_err(|_| "profile-backup-error")?;
                let mut committed = None;
                let result = transfer::apply_tracked(
                    db,
                    plan,
                    &actions,
                    &fields,
                    cancel,
                    |count| {
                        // Intermediate counts can be dropped while the UI is busy.
                        let _ = progress.try_send(count);
                    },
                    |batch| committed = Some(batch),
                );
                if let Some(batch) = committed {
                    schedule(batch);
                }
                match result {
                    Ok(summary) => Ok(Reply::Completed(summary)),
                    Err(StorageError::ImportCancelled) => Ok(Reply::Cancelled),
                    Err(StorageError::ImportAttachmentChanged { row, slot }) => {
                        let path = plan
                            .rows
                            .get(row)
                            .and_then(|r| r.record.attachments.get(slot))
                            .ok_or("import-stale")?;
                        Ok(Reply::AttachmentChanged(format!("#{}  {path}", row + 1)))
                    }
                    Err(error) => Err(import_error(error, "import-write-error")),
                }
            }
            Self::Original(id) => transfer::original(db, id)
                .map(|text| Reply::Original(id, text))
                .map_err(|error| import_error(error, "import-original-error")),
            Self::History => transfer::history(db)
                .map(Reply::History)
                .map_err(|error| import_error(error, "import-history-error")),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
/// Parse a representative EndNote record for identifier display tests.
pub fn identifier_fixture() -> Result<reference_domain::Bibliography, Box<dyn std::error::Error>> {
    let xml = "<record><title>Study</title><pmid>PMID: \u{ff10}123</pmid><doi>https://doi.org/10.1000/A?source=journal</doi></record>";
    Ok(reference_import::parse(Format::EndNoteXml, xml.as_bytes())?
        .into_iter()
        .next()
        .ok_or("missing EndNote record")?
        .work)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn approved_plan_rejects_unconfirmed_overwrites_and_notifies_only_committed_imports()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        drop(reference_storage::SqliteStore::open(&db)?);
        let file = dir.path().join("study.ris");
        let preview = || {
            transfer::preview(
                &db,
                &file,
                reference_import::parser(Format::Ris),
                "lab",
                None,
            )
            .map(Preview)
            .map(Arc::new)
        };
        std::fs::write(&file, "TY  - JOUR\nID  - A\nTI  - Sample\nER  -\n")?;
        let plan = preview()?;
        let mut decisions = Decisions::defaults(&plan);
        assert_eq!(decisions.impact(&plan).selected, 1);
        assert!(decisions.cached.get().is_some());
        *decisions.get_mut(0).ok_or("missing action")? = Action::Skip;
        assert!(decisions.cached.get().is_none());
        assert_eq!(decisions.impact(&plan).selected, 0);
        assert!(Request::approved(plan.clone(), vec![], Selections::new(), true).is_none());
        let request = Request::approved(plan, vec![Action::Insert], Selections::new(), false)
            .ok_or("insert")?;
        let mut changed = None;
        let Reply::Completed(result) = request.run_with_index(
            &db,
            &AtomicBool::new(false),
            async_channel::bounded(1).0,
            |batch| changed = Some(batch),
        )?
        else {
            return Err("expected import".into());
        };
        assert_eq!(changed, Some(result.batch));
        std::fs::write(&file, "TY  - JOUR\nID  - A\nTI  - Updated\nER  -\n")?;
        let plan = preview()?;
        assert_eq!(plan.row(0).ok_or("row")?.status, Status::Changed);
        assert!(
            Request::approved(plan.clone(), vec![Action::Update], Selections::new(), false)
                .is_none()
        );
        let approved = Request::approved(plan, vec![Action::Update], Selections::new(), true)
            .ok_or("update")?;
        std::fs::write(&file, "TY  - JOUR\nID  - A\nTI  - Replaced\nER  -\n")?;
        changed = None;
        assert!(matches!(
            approved.run_with_index(
                &db,
                &AtomicBool::new(false),
                async_channel::bounded(1).0,
                |batch| changed = Some(batch)
            ),
            Err("import-stale")
        ));
        assert_eq!(changed, None);
        std::fs::write(
            &file,
            "TY  - JOUR\nID  - B\nTI  - Other\nER  -\nTY  - JOUR\nID  - C\nTI  - Last\nER  -\n",
        )?;
        let partial = Request::approved(
            preview()?,
            vec![Action::Insert, Action::Keep],
            Selections::new(),
            true,
        )
        .ok_or("partial")?;
        assert!(
            partial
                .run_with_index(
                    &db,
                    &AtomicBool::new(false),
                    async_channel::bounded(1).0,
                    |batch| changed = Some(batch)
                )
                .is_err()
        );
        let partial = changed.ok_or("missed committed batch")?;
        assert_eq!(
            reference_storage::SqliteStore::reader(&db)?
                .import_page(partial, -1)?
                .len(),
            1
        );
        Ok(())
    }
    #[test]
    fn conflicting_and_deleted_records_never_default_to_writes() {
        assert_eq!(choices(Status::New), [Action::Insert, Action::Skip]);
        assert_eq!(choices(Status::Existing), [Action::Keep, Action::Skip]);
        assert_eq!(
            choices(Status::Changed),
            [Action::Skip, Action::Keep, Action::Update]
        );
        for status in [Status::Ambiguous, Status::KeyConflict, Status::Merged] {
            assert_eq!(choices(status), [Action::Skip, Action::Separate]);
        }
        for status in [Status::Trashed, Status::Invalid] {
            assert_eq!(choices(status), [Action::Skip]);
        }
    }

    #[test]
    fn preview_only_does_not_write_and_overwrites_need_confirmation() {
        assert!(!may_apply(&[], true));
        assert!(!may_apply(&[Action::Skip], true));
        assert!(may_apply(&[Action::Skip, Action::Insert], false));
        assert!(!may_apply(&[Action::Keep, Action::Update], false));
        assert!(may_apply(&[Action::Keep, Action::Update], true));
        assert!(!may_apply(&[Action::Reconcile], false));
        assert!(may_apply(&[Action::Reconcile], true));
    }

    #[test]
    fn user_supplied_library_name_survives_a_file_rename() {
        assert_eq!(source_id(Path::new("folder/input.bib"), "  "), "input");
        assert_eq!(
            source_id(Path::new("folder/other.bib"), " old name "),
            "old name"
        );
    }

    #[test]
    fn history_retry_previews_only_pending_rows_and_reports_wrong_input()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        drop(reference_storage::SqliteStore::open(&db)?);
        let file = dir.path().join("records.ris");
        let raw = "TY  - JOUR\nID  - A\nTI  - One\nER  -\nTY  - JOUR\nID  - B\nTI  - Two\nER  -\n";
        std::fs::write(&file, raw)?;
        let source = "test";
        let plan = transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            source,
            None,
        )?;
        let flag = AtomicBool::new(false);
        let prior = transfer::apply(&db, &plan, &[Action::Skip, Action::Insert], &flag, |_| {
            flag.store(true, Ordering::Relaxed)
        })?;
        let request = || {
            Request::Preview {
                file: file.clone(),
                source: source.into(),
                format: Format::Ris,
                root: None,
                resume: Some(prior.batch),
            }
            .run(&db, &AtomicBool::new(false), async_channel::bounded(1).0)
        };
        let Reply::Preview(retry) = request()? else {
            return Err("preview missing".into());
        };
        assert_eq!(retry.rows().len(), 1);
        assert_eq!(retry.row(0).ok_or("row")?.record.work.title, "Two");
        assert_eq!(retry.resumed_from(), Some(prior.batch));
        std::fs::write(&file, raw.replace("One", "Different"))?;
        assert!(matches!(request(), Err("recovery36-source-mismatch")));
        Ok(())
    }

    #[test]
    fn import_worker_names_changed_pdf_and_stops_on_destination_replacement()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let db = root.join("library.sqlite3");
        let file = root.join("study.ris");
        let pdf = root.join("article.pdf");
        drop(reference_storage::SqliteStore::open(&db)?);
        std::fs::write(&file, "TY  - JOUR\nTI  - Study\nL1  - article.pdf\nER  -\n")?;
        std::fs::write(&pdf, b"%PDF-1.7 A")?;
        let plan = Arc::new(Preview(transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::Ris),
            "study",
            Some(root),
        )?));
        let apply = || {
            Request::approved(plan.clone(), vec![Action::Insert], Selections::new(), false)
                .ok_or("insert")?
                .run(&db, &AtomicBool::new(false), async_channel::bounded(1).0)
        };
        std::fs::write(&pdf, b"%PDF-1.7 B")?;
        assert!(matches!(apply(), Ok(Reply::AttachmentChanged(name)) if name == "#1  article.pdf"));
        std::fs::rename(&db, root.join("old"))?;
        drop(reference_storage::SqliteStore::open(&db)?);
        assert!(matches!(apply(), Err("import-target-changed")));
        assert!(transfer::history(&db)?.is_empty());
        Ok(())
    }

    #[test]
    fn worker_preview_is_read_only_and_matching_row_can_show_its_saved_original()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("test.sqlite3");
        drop(reference_storage::SqliteStore::open(&db)?);
        let file = dir.path().join("records.bib");
        let raw = "@article{Study,title={Original},year={2020}}";
        std::fs::write(&file, raw)?;
        let read = || Request::Preview {
            file: file.clone(),
            format: Format::BibTex,
            source: "lab".into(),
            root: None,
            resume: None,
        };
        let run = |request: Request| {
            request.run(&db, &AtomicBool::new(false), async_channel::bounded(1).0)
        };
        let Reply::Preview(plan) = run(read())? else {
            return Err("preview missing".into());
        };
        assert_eq!(plan.row(0).ok_or("row")?.status, Status::New);
        let Reply::History(batches) = run(Request::History)? else {
            return Err("history missing".into());
        };
        assert!(batches.is_empty());
        let Reply::Completed(summary) =
            run(
                Request::approved(plan, vec![Action::Insert], Selections::new(), false)
                    .ok_or("insert")?,
            )?
        else {
            return Err("apply failed".into());
        };
        assert_eq!(summary.added, 1);
        let Reply::Preview(again) = run(read())? else {
            return Err("repeat preview missing".into());
        };
        let id = again
            .row(0)
            .ok_or("row")?
            .existing
            .ok_or("missing match")?
            .id;
        let Reply::Original(saved_id, text) = run(Request::Original(id))? else {
            return Err("missing original".into());
        };
        assert_eq!(saved_id, id);
        assert_eq!(text.as_deref(), Some(raw));
        std::fs::write(&file, "@article{Study,title={Changed},year={2021}}")?;
        assert!(matches!(
            run(
                Request::approved(again, vec![Action::Keep], Selections::new(), false)
                    .ok_or("keep")?
            ),
            Err("import-stale")
        ));
        Ok(())
    }
}
