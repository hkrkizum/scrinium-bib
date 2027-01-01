//! Local execution of tracked bibliography updates, independent of any window.
use crate::{
    config::changes::{self, Batch, Unsubscribe},
    services::publishing::{Registry, Status},
};
pub use reference_services::publication::Change;
use reference_services::publication::{Update, update_all};
use reference_storage::LibraryFile;
use std::{
    io,
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
    time::Duration,
};

/// Local causes of an unsuccessful automatic check. Manual review is a
/// successful check and is reported separately as Change::NeedsReview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The output was edited outside the application.
    ExternalEdit,
    /// The selection or its reference identities changed.
    Source,
    /// The link belongs to a different library.
    Library,
    /// An interrupted operation must be resolved first.
    Interrupted,
    /// The output could not be written.
    Write,
    /// The local registry is unavailable or changed during the check.
    Registry,
}

impl Problem {
    // Interpret the registry adapter's legacy codes only at this boundary.
    fn classify(reason: &'static str) -> Self {
        match reason {
            "sync-external" => Self::ExternalEdit,
            "sync-source" | "project-key" => Self::Source,
            "sync-library" => Self::Library,
            "repair36-waiting" => Self::Interrupted,
            "quarto-write" => Self::Write,
            _ => Self::Registry,
        }
    }
}

/// The outcome for one canonical link or project bibliography path.
pub type Receipt = Update<PathBuf, Problem>;

/// Failure to enumerate outputs is distinct from per-file errors.
pub type Report = Result<Vec<Receipt>, Problem>;

/// Check affected links and project bibliographies without authorizing key changes.
/// An enumeration failure means the complete report is unavailable. AutoRefresh
/// also delivers the individual receipts for destinations it could enumerate.
pub fn refresh(path: &Path, batch: &Batch) -> Report {
    let (rows, problem) = check(path, batch);
    problem.map_or(Ok(rows), Err)
}

fn check(path: &Path, batch: &Batch) -> (Vec<Receipt>, Option<Problem>) {
    let registry = match Registry::local(path) {
        Ok(registry) => registry,
        Err(reason) => return (Vec::new(), Some(Problem::classify(reason))),
    };
    // Attempt both enumerations. Each write still checks ownership against
    // both stores and fails closed when the other store cannot be verified.
    let (mut rows, mut problem) = match apply(&registry, batch) {
        Ok(rows) => (rows, None),
        Err(problem) => (Vec::new(), Some(problem)),
    };
    match registry.refresh_projects(batch) {
        Ok(projects) => rows.extend(projects.into_iter().map(|update| Receipt {
            target: update.target.path,
            result: update.result.map_err(Problem::classify),
        })),
        Err(reason) => problem = Some(Problem::classify(reason)),
    }
    (rows, problem)
}

fn apply(registry: &Registry, batch: &Batch) -> Report {
    let links = registry.list().map_err(Problem::classify)?;
    Ok(update_all(
        links,
        |link| link.affected(batch),
        |link| match registry.run(link, None) {
            Ok(Status::Updated) => Ok(Change::Updated),
            Ok(Status::TrackingPending) => Ok(Change::TrackingPending),
            Ok(Status::Same) => Ok(Change::Unchanged),
            Ok(Status::Review { .. }) => Ok(Change::NeedsReview),
            Err(reason) => Err(Problem::classify(reason)),
        },
    )
    .into_iter()
    .map(|update| Update {
        target: update.target.path,
        result: update.result,
    })
    .collect())
}

/// A single subscription. Dropping it stops new work and drains accepted
/// changes on its own thread. A short-lived CLI can call finish before exit.
pub struct AutoRefresh {
    pub(super) database: PathBuf,
    stop: Unsubscribe,
    worker: Option<JoinHandle<()>>,
}

impl AutoRefresh {
    /// Catch up at startup, then group bursts in a fixed 650 ms window.
    /// The observer runs off the UI thread and must not block on the UI.
    /// If one catalog cannot be listed, report that failure and any receipts
    /// obtained from the other catalog separately.
    pub fn start(
        path: &Path,
        mut observe: impl FnMut(Report) + Send + 'static,
    ) -> io::Result<Self> {
        let file = LibraryFile::capture(path)?;
        let db = path.to_owned();
        Self::listen(path, Duration::from_millis(650), move |batch| {
            if LibraryFile::capture(&db).as_ref().ok() != Some(&file) {
                observe(Err(Problem::Library));
                return;
            }
            let (rows, problem) = check(&db, &batch);
            if let Some(error) = problem {
                observe(Err(error));
            }
            if !rows.is_empty() || problem.is_none() {
                observe(Ok(rows));
            }
        })
    }

    fn listen(
        path: &Path,
        interval: Duration,
        mut consume: impl FnMut(Batch) + Send + 'static,
    ) -> io::Result<Self> {
        let inbox = changes::catch_up(path);
        let stop = inbox.disconnect();
        let worker = thread::Builder::new()
            .name("bibliography-updates".into())
            .spawn(move || {
                while inbox.events.recv_blocking().is_ok() {
                    let start = std::time::Instant::now();
                    while !inbox.events.is_closed() {
                        let Some(remaining) = interval.checked_sub(start.elapsed()) else {
                            break;
                        };
                        thread::park_timeout(remaining);
                    }
                    consume(inbox.take());
                }
            })?;
        Ok(Self {
            database: path.to_owned(),
            stop,
            worker: Some(worker),
        })
    }

    fn stop(&mut self) -> Option<JoinHandle<()>> {
        let handle = self.worker.take()?;
        self.stop.close();
        handle.thread().unpark();
        Some(handle)
    }

    /// Stop accepting new changes, flush the last batch and wait for the observer.
    pub fn finish(mut self) -> io::Result<()> {
        if let Some(worker) = self.stop() {
            worker
                .join()
                .map_err(|_| io::Error::other("Bibliography update thread failed"))?;
        }
        Ok(())
    }
}

impl Drop for AutoRefresh {
    fn drop(&mut self) {
        // The worker owns the final write. Never wait for disk I/O on the UI thread.
        drop(self.stop());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::changes;
    use reference_domain::ReferenceId;
    use std::sync::mpsc::channel;

    type Test = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn close_flushes_a_queued_change_without_broadcasting_startup_to_other_clients() -> Test {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("db");
        let observer = changes::subscribe(&path);
        let (send, received) = channel();
        let updates = AutoRefresh::listen(&path, Duration::from_secs(60), move |batch| {
            let _ = send.send(batch);
        })?;
        assert!(observer.events.is_empty());
        changes::paper_changed(&path, ReferenceId(2));
        crate::services::operations::close_library(None, Some(updates))?;
        let only = received.try_recv()?;
        assert!(only.all);
        assert!(received.try_recv().is_err());
        assert!(!observer.take().all);
        Ok(())
    }

    #[test]
    fn changes_during_a_write_survive_a_detached_view_and_do_not_cross_libraries() -> Test {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("active");
        let (send, received) = channel();
        let (proceed, gate) = channel();
        let updates = AutoRefresh::listen(&path, Duration::ZERO, move |batch| {
            let first = batch.all;
            let _ = send.send(batch);
            if first {
                let _ = gate.recv_timeout(Duration::from_secs(5));
            }
        })?;
        let wait = || received.recv_timeout(Duration::from_secs(5));
        assert!(wait()?.all);
        changes::changed(&dir.path().join("other"));
        changes::paper_changed(&path, ReferenceId(7));
        changes::paper_changed(&path, ReferenceId(7));
        changes::attachment_changed(&path, ReferenceId(9));
        drop(updates);
        changes::paper_changed(&path, ReferenceId(8));
        proceed.send(())?;
        let batch = wait()?;
        assert!(!batch.all);
        assert_eq!(batch.papers, [ReferenceId(7)].into());
        assert_eq!(batch.attachments, [ReferenceId(9)].into());
        assert!(matches!(
            wait(),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        ));
        Ok(())
    }
}

#[cfg(test)]
mod storage {
    use super::*;
    use crate::services::{publishing::Source, samples::samples};
    use reference_application::Library;
    use reference_citation::quarto;
    use reference_storage::SqliteStore;

    #[test]
    fn edited_file_stays_intact_while_an_independent_link_updates()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let db = root.path().join("library.sqlite3");
        let mut library = Library::new(SqliteStore::open(&db)?);
        let mut metadata = samples(None)?[0].bibliography.clone();
        let id = library.register("test", &metadata)?;
        let rows = SqliteStore::read_selection(&db, &[id])?;
        let registry = Registry::isolated(root.path(), &db)?;
        let export = quarto::prepare(&rows)?;
        let paths = [
            root.path().join("changed.json"),
            root.path().join("tracked.json"),
        ];
        for file in &paths {
            export.save(file)?;
            registry.track(file, Source::Fixed(vec![id.0]), &rows, &export)?;
        }
        metadata.title = "Updated title".into();
        library.edit(&rows[0], &metadata)?;
        std::fs::write(&paths[0], "external edit")?;
        let batch = Batch {
            all: true,
            ..Batch::default()
        };
        let report = apply(&registry, &batch).map_err(|_| "registry")?;
        assert_eq!(report.len(), 2);
        assert!(
            report
                .iter()
                .any(|r| r.target == paths[0] && r.result == Err(Problem::ExternalEdit))
        );
        assert!(
            report
                .iter()
                .any(|r| r.target == paths[1] && r.result == Ok(Change::Updated))
        );
        assert_eq!(std::fs::read_to_string(&paths[0])?, "external edit");
        assert!(std::fs::read_to_string(&paths[1])?.contains("Updated title"));
        assert!(
            apply(&registry, &batch)
                .map_err(|_| "registry")?
                .iter()
                .any(|r| r.target == paths[1] && r.result == Ok(Change::Unchanged))
        );
        Ok(())
    }
}
