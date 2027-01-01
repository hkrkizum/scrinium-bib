//! Reserve CPU for writing. Manual limits remain available for unusual hosts.
#[derive(Clone, Copy)]
pub(crate) enum Budget {
    Writing,
    Balanced,
    Burst,
}
impl Budget {
    pub(crate) fn threads(self, cores: usize) -> usize {
        match self {
            Self::Writing => cores / 2,
            Self::Balanced => cores.saturating_sub(1),
            Self::Burst => cores,
        }
        .clamp(1, 64)
    }
    pub(crate) fn current(self) -> usize {
        self.threads(std::thread::available_parallelism().map_or(1, usize::from))
    }
}

use super::{
    error::Failure,
    index::{Session, active, batches},
    pdf,
    terms::precompute_pages,
};
use reference_domain::ReferenceId;
use reference_storage::{
    SqliteStore,
    transfer::PendingIndex,
    vectors::{Cache, Ticket},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Change {
    Resume,
    Reconcile(i64),
    Paper(ReferenceId),
    Attachment(ReferenceId),
    Import(i64, i64),
}
#[derive(Default)]
pub(super) struct Pending(BTreeSet<(PathBuf, Change)>);
impl Pending {
    pub(super) fn add(&mut self, path: &Path, change: Change) {
        if self.0.contains(&(path.to_owned(), Change::Reconcile(0))) {
            return;
        }
        if change == Change::Reconcile(0)
            || (self.0.len() >= 1024 && self.0.iter().filter(|(p, _)| p == path).count() >= 1024)
        {
            self.remove(path);
            self.0.insert((path.to_owned(), Change::Reconcile(0)));
        } else {
            self.0.insert((path.to_owned(), change));
        }
    }
    fn remove(&mut self, path: &Path) {
        self.0.retain(|(p, _)| p != path);
    }
    fn contains(&self, path: &Path) -> bool {
        self.0.iter().any(|(p, _)| p == path)
    }
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }
}
#[derive(Default)]
struct State {
    pending: Pending,
    failures: BTreeMap<PathBuf, &'static str>,
    running: bool,
    interactive: usize,
    touched: Option<Instant>,
}
static QUEUE: std::sync::LazyLock<Mutex<State>> = std::sync::LazyLock::new(Mutex::default);
static PAUSE: AtomicBool = AtomicBool::new(false);
fn state() -> std::sync::MutexGuard<'static, State> {
    QUEUE.lock().unwrap_or_else(|p| p.into_inner())
}
pub(crate) struct Priority;
pub(crate) fn foreground() -> Priority {
    state().interactive += 1;
    PAUSE.store(true, Ordering::Release);
    Priority
}
impl Drop for Priority {
    fn drop(&mut self) {
        let mut s = state();
        s.interactive -= 1;
        s.touched = Some(Instant::now());
    }
}

pub(crate) fn enqueue(path: &Path, change: Change, decode: pdf::Decoder) {
    let mut s = state();
    s.pending.add(path, change);
    s.touched = Some(Instant::now());
    if !s.running {
        s.running = std::thread::Builder::new()
            .name("index-updates".into())
            .spawn(move || drain(decode))
            .is_ok();
        if !s.running {
            s.failures.insert(path.to_owned(), "worker");
        }
    }
}
// Mirror failures in memory if the sidecar itself cannot be written.
pub(super) fn last_failure(path: &Path) -> Option<&'static str> {
    state().failures.get(path).copied()
}

fn category(error: &Failure) -> &'static str {
    match error {
        Failure::Database => "database",
        Failure::Model(reason) if reason.contains("Insufficient free space") => "space",
        Failure::NoModel | Failure::Model(_) => "model",
        _ => "changed",
    }
}

struct Batch {
    cache: Cache,
    ticket: Ticket,
    imports: PendingIndex,
}
impl Batch {
    // Only an explicitly enabled automatic index can trigger startup work.
    // Persist one marker per library burst before the debounce interval.
    fn claim(path: &Path, startup: bool) -> Result<Option<(Self, bool)>, Failure> {
        let (status, revision) = Cache::review(path)?;
        if !super::index::parse(status)?.1.is_some_and(|m| m.automatic) {
            return Ok(None);
        }
        let mut cache = Cache::open(path)?;
        if !cache.matches(&revision) {
            return Err(Failure::Stale);
        }
        let imports = PendingIndex::read(path)?;
        if startup && imports.batches().len() == 0 && !cache.needs_update()? {
            return Ok(None);
        }
        let ticket = cache.begin_update()?;
        let resume = ticket.resume_required();
        Ok(Some((
            Self {
                cache,
                ticket,
                imports,
            },
            resume,
        )))
    }

    fn finish(self, path: &Path, error: Option<&'static str>) {
        if self.cache.end_update(&self.ticket, error).is_err()
            || (error.is_none() && self.imports.acknowledge().is_err())
        {
            state().failures.insert(path.to_owned(), "database");
        } else {
            state().failures.remove(path);
        }
    }
}
fn drain(decode: pdf::Decoder) {
    let mut batches = BTreeMap::new();
    loop {
        let (path, change) = {
            let mut s = state();
            let Some((path, change)) = s.pending.0.first().cloned() else {
                s.running = false;
                return;
            };
            // Mark every library before waiting for idle, even while a
            // previous library still has a long reconciliation in progress.
            if let Some((path, change)) = s
                .pending
                .0
                .iter()
                .find(|(p, _)| !batches.contains_key(p))
                .cloned()
            {
                drop(s);
                let claim = Batch::claim(&path, change == Change::Resume);
                let mut s = state();
                match claim {
                    Ok(None) if change == Change::Resume => {
                        s.pending.0.remove(&(path, change));
                    }
                    Ok(None) => s.pending.remove(&path),
                    Ok(Some((batch, resume))) => {
                        if resume {
                            s.pending.add(&path, Change::Reconcile(0));
                        } else if batch.imports.batches().len() > 0 {
                            s.pending.0.remove(&(path.clone(), Change::Resume));
                            for id in batch.imports.batches() {
                                s.pending.add(&path, Change::Import(id, -1));
                            }
                        }
                        batches.insert(path, batch);
                    }
                    Err(error) => {
                        s.pending.remove(&path);
                        s.failures.insert(path, category(&error));
                    }
                }
                continue;
            }
            if s.interactive != 0
                || s.touched
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
            {
                drop(s);
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            PAUSE.store(false, Ordering::Release);
            s.pending.0.remove(&(path.clone(), change));
            (path, change)
        };
        let next = update(&path, change, &PAUSE, decode);
        let mut s = state();
        if PAUSE.load(Ordering::Acquire) {
            s.pending.add(&path, change);
            continue;
        }
        let error = match next {
            Ok(Some(more)) => {
                s.pending.add(&path, more);
                None
            }
            Ok(None) => None,
            Err(reason) => {
                // The durable marker restarts a full sweep, so a failed model
                // should not be launched again for each item in this burst.
                s.pending.remove(&path);
                Some(category(&reason))
            }
        };
        if !s.pending.contains(&path)
            && let Some(batch) = batches.remove(&path)
        {
            drop(s);
            batch.finish(&path, error);
        }
    }
}
pub(super) fn update(
    path: &Path,
    change: Change,
    stop: &AtomicBool,
    decode: pdf::Decoder,
) -> Result<Option<Change>, Failure> {
    let Some(mut model) = active(path)?.filter(|m| m.automatic) else {
        return Ok(None);
    };
    let (ids, next) = match change {
        Change::Resume | Change::Reconcile(_) => {
            let after = match change {
                Change::Reconcile(after) => after,
                _ => 0,
            };
            let page = SqliteStore::reader(path)?.vector_page(after)?;
            let next = page.last().map(|id| Change::Reconcile(id.0));
            (page, next)
        }
        Change::Paper(id) => (vec![id], None),
        Change::Attachment(_) if !model.include_pdf => return Ok(None),
        Change::Attachment(id) => (vec![id], None),
        Change::Import(batch, after) => {
            let page = SqliteStore::reader(path)?.import_page(batch, after)?;
            let next = page.last().map(|(pos, _)| Change::Import(batch, *pos));
            (page.into_iter().map(|(_, id)| id).collect(), next)
        }
    };
    if ids.is_empty() {
        return Ok(None);
    }
    if model.include_pdf {
        pdf::refresh(path, &ids, false, stop, |_, _, _| {}, decode)?;
        // Optional lexical storage may be full. Keep the neural update available.
        if matches!(
            precompute_pages(path, &ids, stop, |_| {}),
            Err(Failure::Stopped)
        ) {
            return Err(Failure::Stopped);
        }
    }
    let expected = serde_json::to_string(&model).map_err(|e| e.to_string())?;
    model.threads = model.threads.min(Budget::Writing.current());
    model.batch = model.batch.min(4);
    let mut session = Session::open(path, &model, stop)?;
    // Never activate a generation or override a newer foreground selection.
    if session.selected()?.as_deref() != Some(&expected) {
        return Err(Failure::Stale);
    }
    batches(path, &model, &ids, model.include_pdf, stop, |items| {
        session.scan(&items, false, |_, _| {}, |_, _| {})?;
        Ok(())
    })?;
    session.park();
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_burst_is_coalesced_without_losing_the_last_change_or_other_libraries() {
        let mut queue = Pending::default();
        let a = Path::new("a");
        let b = Path::new("b");
        queue.add(b, Change::Import(1, 0));
        for i in 1..=1025 {
            queue.add(a, Change::Paper(ReferenceId(i)));
        }
        assert_eq!(queue.len(), 2);
        assert!(queue.0.contains(&(a.to_owned(), Change::Reconcile(0))));
        assert!(queue.0.contains(&(b.to_owned(), Change::Import(1, 0))));
    }

    #[test]
    fn startup_resumes_only_incomplete_automatic_work() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library");
        SqliteStore::open(&path)?;
        assert!(Batch::claim(&path, true)?.is_none());
        let mut model = super::super::Model::preset(0, dir.path())?;
        model.automatic = true;
        let mut cache = Cache::open(&path)?;
        cache.activate(&model.generation()?, &serde_json::to_string(&model)?, &[])?;
        assert!(Batch::claim(&path, true)?.is_none());
        let (first, resume) = Batch::claim(&path, false)?.ok_or("new")?;
        assert!(!resume);
        drop(first);
        let (again, resume) = Batch::claim(&path, true)?.ok_or("resume")?;
        assert!(resume);
        again.finish(&path, Some("model"));
        let usage = super::super::settings(&path)?.usage;
        assert!(usage.pending);
        assert_eq!(usage.failure, "model");
        let (last, resume) = Batch::claim(&path, true)?.ok_or("retry")?;
        assert!(resume);
        last.finish(&path, None);
        assert!(Batch::claim(&path, true)?.is_none());
        assert_eq!(super::super::settings(&path)?.usage.failure, "");

        // Process exit before the application can schedule the import.
        use reference_storage::transfer::{self, Action};
        let file = dir.path().join("sample.ris");
        std::fs::write(&file, "TY  - JOUR\nTI  - Paper\nER  -\n")?;
        let plan = transfer::preview(
            &path,
            &file,
            reference_import::parser(transfer::Format::Ris),
            "lab",
            None,
        )?;
        let receipt = transfer::apply(
            &path,
            &plan,
            &[Action::Insert],
            &AtomicBool::new(false),
            |_| {},
        )?;
        let (job, resume) = Batch::claim(&path, true)?.ok_or("import receipt")?;
        assert!(!resume);
        assert_eq!(job.imports.batches().collect::<Vec<_>>(), [receipt.batch]);
        job.finish(&path, Some("model"));
        assert_eq!(PendingIndex::read(&path)?.batches().len(), 1);
        let (job, resume) = Batch::claim(&path, true)?.ok_or("retry import")?;
        assert!(resume);
        job.finish(&path, None);
        assert_eq!(PendingIndex::read(&path)?.batches().len(), 0);
        assert!(Batch::claim(&path, true)?.is_none());
        Ok(())
    }
}
