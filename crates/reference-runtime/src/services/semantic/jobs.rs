//! Reserve CPU for writing. Manual limits remain available for unusual hosts.
#[derive(Clone, Copy)]
pub enum Budget {
    Writing,
    Balanced,
    Burst,
}
impl Budget {
    pub fn threads(self, cores: usize) -> usize {
        match self {
            Self::Writing => cores / 2,
            Self::Balanced => cores.saturating_sub(1),
            Self::Burst => cores,
        }
        .clamp(1, 64)
    }
    pub fn current(self) -> usize {
        self.threads(std::thread::available_parallelism().map_or(1, usize::from))
    }
}

use super::{
    error::Failure,
    index::{Session, active, batches},
    pdf,
    terms::precompute_pages,
};
use crate::services::child::WorkerProgram;
use reference_domain::ReferenceId;
use reference_storage::{
    SqliteStore,
    transfer::PendingIndex,
    vectors::{Cache, Ticket},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    Resume,
    Reconcile(i64),
    Paper(ReferenceId),
    Attachment(ReferenceId),
    Import(i64, i64),
}
type Decoder = dyn Fn(&[u8], &AtomicBool) -> Result<Vec<String>, pdf::Decode> + Send + Sync;

#[derive(Clone)]
enum Extraction {
    Host(pdf::Decoder),
    Custom(Arc<Decoder>),
}

/// Keep the decoder and native worker together from submission to the final page.
#[derive(Clone)]
pub(crate) struct Execution {
    program: WorkerProgram,
    extraction: Extraction,
}

impl Execution {
    /// Use the desktop entry point for native inference.
    pub(crate) fn host(decode: pdf::Decoder) -> Self {
        Self {
            program: WorkerProgram::default(),
            extraction: Extraction::Host(decode),
        }
    }

    /// Keep both adapters alive until all requests drain.
    pub(crate) fn new(program: WorkerProgram, decode: Arc<Decoder>) -> Self {
        Self {
            program,
            extraction: Extraction::Custom(decode),
        }
    }

    fn matches(&self, other: &Self) -> bool {
        self.program == other.program
            && match (&self.extraction, &other.extraction) {
                (Extraction::Host(a), Extraction::Host(b)) => std::ptr::fn_addr_eq(*a, *b),
                (Extraction::Custom(a), Extraction::Custom(b)) => Arc::ptr_eq(a, b),
                _ => false,
            }
    }

    /// Bind the selected worker to one library.
    pub(crate) fn inference<'a>(&self, path: &'a Path) -> super::Inference<'a> {
        super::Inference::new(path, self.program.clone())
    }

    /// Run this execution's decoder without a queue lock.
    pub(crate) fn decode(
        &self,
        bytes: &[u8],
        stop: &AtomicBool,
    ) -> Result<Vec<String>, pdf::Decode> {
        match &self.extraction {
            Extraction::Host(decode) => decode(bytes, stop),
            Extraction::Custom(decode) => decode(bytes, stop),
        }
    }

    /// Schedule one change, preserving the execution for later pages.
    pub(crate) fn enqueue(&self, path: &Path, change: Change) {
        let mut s = state();
        s.pending.add(path, change, self);
        if !s.running {
            s.running = std::thread::Builder::new()
                .name("index-updates".into())
                .spawn(drain)
                .is_ok();
            if !s.running {
                s.failures.insert(path.to_owned(), "worker");
            }
        }
    }

    /// Signal active work and mark queued work for durable recovery.
    pub(crate) fn cancel(&self, path: &Path) {
        let mut s = state();
        for group in &mut s.pending.groups {
            if group.path == path && group.execution.matches(self) {
                group.cancelled = true;
                group.stop.store(true, Ordering::Release);
            }
        }
    }
}

const MAX_CHANGES: usize = 1024;

// Only clones of one request context in the same library share a debounce,
// cancellation flag and overflow reconciliation. A dropped caller is harmless.
struct Group {
    path: PathBuf,
    execution: Execution,
    changes: BTreeSet<Change>,
    touched: Instant,
    stop: Arc<AtomicBool>,
    cancelled: bool,
}
impl Group {
    fn add(&mut self, change: Change) {
        let sweep = Change::Reconcile(0);
        if self.changes.contains(&sweep) {
            return;
        }
        if change == sweep || self.changes.len() >= MAX_CHANGES {
            self.changes.clear();
            self.changes.insert(sweep);
        } else {
            self.changes.insert(change);
        }
    }
}

#[derive(Default)]
pub(super) struct Pending {
    groups: VecDeque<Group>,
}
impl Pending {
    pub(super) fn add(&mut self, path: &Path, change: Change, execution: &Execution) {
        if let Some(group) = self
            .groups
            .iter_mut()
            .find(|g| !g.cancelled && g.path == path && g.execution.matches(execution))
        {
            group.touched = Instant::now();
            group.add(change);
        } else {
            self.groups.push_back(Group {
                path: path.to_owned(),
                execution: execution.clone(),
                changes: BTreeSet::from([change]),
                touched: Instant::now(),
                stop: Arc::default(),
                cancelled: false,
            });
        }
    }
    fn contains(&self, path: &Path) -> bool {
        self.groups.iter().any(|g| g.path == path)
    }
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.groups.iter().map(|g| g.changes.len()).sum()
    }
}

#[derive(Default)]
struct State {
    pending: Pending,
    failures: BTreeMap<PathBuf, &'static str>,
    running: bool,
    active: Option<Arc<AtomicBool>>,
    interactive: usize,
    touched: Option<Instant>,
}
static QUEUE: std::sync::LazyLock<Mutex<State>> = std::sync::LazyLock::new(Mutex::default);
fn state() -> std::sync::MutexGuard<'static, State> {
    QUEUE.lock().unwrap_or_else(|p| p.into_inner())
}
pub struct Priority;
pub fn foreground() -> Priority {
    let mut s = state();
    s.interactive += 1;
    if let Some(stop) = s.active.take() {
        stop.store(true, Ordering::Release);
    }
    Priority
}
impl Drop for Priority {
    fn drop(&mut self) {
        let mut s = state();
        s.interactive -= 1;
        s.touched = Some(Instant::now());
    }
}

/// Submit an update with a function decoder and the desktop's native worker.
pub fn enqueue(path: &Path, change: Change, decode: pdf::Decoder) {
    Execution::host(decode).enqueue(path, change);
}
// Mirror failures in memory if the sidecar itself cannot be written.
pub(super) fn last_failure(path: &Path) -> Option<&'static str> {
    state().failures.get(path).copied()
}

fn category(error: &Failure) -> &'static str {
    match error {
        Failure::Database => "database",
        Failure::Worker => "worker",
        Failure::Stopped => "cancelled",
        Failure::Model(reason) if reason.contains("Insufficient free space") => "space",
        Failure::NoModel | Failure::Model(_) => "model",
        _ => "changed",
    }
}

struct Batch {
    cache: Cache,
    ticket: Ticket,
    imports: PendingIndex,
    error: Option<&'static str>,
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
                error: None,
            },
            resume,
        )))
    }

    fn finish(self, path: &Path) {
        if self.cache.end_update(&self.ticket, self.error).is_err()
            || (self.error.is_none() && self.imports.acknowledge().is_err())
        {
            state().failures.insert(path.to_owned(), "database");
        } else {
            state().failures.remove(path);
        }
    }
}
// A library has just one durable update ticket, even when several hosts
// contribute work. One failed group keeps the marker but never drops its peers.
fn claim(path: &Path, startup: bool, batches: &mut BTreeMap<PathBuf, Batch>) {
    let result = Batch::claim(path, startup);
    let mut s = state();
    let groups = &mut s.pending.groups;
    match result {
        Ok(None) if startup => groups.retain_mut(|g| {
            if g.path == path {
                g.changes.remove(&Change::Resume);
            }
            !g.changes.is_empty()
        }),
        Ok(None) => groups.retain(|g| g.path != path),
        Err(error) => {
            groups.retain(|g| g.path != path);
            s.failures.insert(path.to_owned(), category(&error));
        }
        Ok(Some((batch, resume))) => {
            // Explicit import requests keep their own worker. Only recovered
            // imports without a queued owner need the startup context.
            let recovered = batch
                .imports
                .batches()
                .map(|id| Change::Import(id, -1))
                .filter(|change| {
                    !groups
                        .iter()
                        .any(|g| g.path == path && g.changes.contains(change))
                })
                .take(MAX_CHANGES + 1)
                .collect::<Vec<_>>();
            if let Some(group) = groups.iter_mut().find(|g| g.path == path) {
                if resume {
                    group.add(Change::Reconcile(0));
                } else if batch.imports.batches().len() > 0 {
                    group.changes.remove(&Change::Resume);
                    for change in recovered {
                        group.add(change);
                    }
                }
            }
            groups.retain(|g| !g.changes.is_empty());
            batches.insert(path.to_owned(), batch);
        }
    }
}

fn drain() {
    let mut batches = BTreeMap::new();
    let idle = Duration::from_secs(1);
    loop {
        let mut s = state();
        if s.pending.groups.is_empty() {
            s.running = false;
            return;
        }
        // Claim all libraries before waiting for idle. Never hold the queue
        // mutex across database operations, decoder callbacks or inference.
        if let Some(group) = s
            .pending
            .groups
            .iter()
            .find(|g| !batches.contains_key(&g.path))
        {
            let path = group.path.clone();
            let startup = group.changes.contains(&Change::Resume);
            drop(s);
            claim(&path, startup, &mut batches);
            continue;
        }
        let busy = s.interactive != 0 || s.touched.is_some_and(|t| t.elapsed() < idle);
        let Some(index) = s
            .pending
            .groups
            .iter()
            .position(|g| g.cancelled || (!busy && g.touched.elapsed() >= idle))
        else {
            drop(s);
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        // Leave the group in the queue until completion. Concurrent commits
        // accumulate there and cancellation can signal precisely this attempt.
        let group = &mut s.pending.groups[index];
        let Some(change) = group.changes.pop_first() else {
            continue;
        };
        let path = group.path.clone();
        let execution = group.execution.clone();
        let stop = group.stop.clone();
        s.active = Some(stop.clone());
        drop(s);
        let next = update(&path, change, &stop, &execution);
        let mut s = state();
        let paused = s.active.take().is_none();
        // Only the drain thread removes groups. Enqueuers only append.
        let Some(mut group) = s.pending.groups.remove(index) else {
            continue;
        };
        let error = if group.cancelled {
            Some("cancelled")
        } else if paused {
            group.stop.store(false, Ordering::Release);
            group.add(change);
            None
        } else {
            match next {
                Ok(more) => {
                    if let Some(more) = more {
                        group.add(more);
                    }
                    None
                }
                Err(reason) => Some(category(&reason)),
            }
        };
        if error.is_none() && !group.changes.is_empty() {
            s.pending.groups.push_back(group);
        }
        if let Some(error) = error
            && let Some(batch) = batches.get_mut(&path)
        {
            batch.error = Some(error);
        }
        if !s.pending.contains(&path)
            && let Some(batch) = batches.remove(&path)
        {
            drop(s);
            batch.finish(&path);
        }
    }
}
pub(super) fn update(
    path: &Path,
    change: Change,
    stop: &AtomicBool,
    execution: &Execution,
) -> Result<Option<Change>, Failure> {
    if stop.load(Ordering::Acquire) {
        return Err(Failure::Stopped);
    }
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
        pdf::refresh(
            path,
            &ids,
            false,
            stop,
            |_, _, _| {},
            |bytes, stop| execution.decode(bytes, stop),
        )?;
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
    let acquire = |path: &Path, model: &super::Model, stop: &AtomicBool| {
        super::pool::Lease::acquire_with(path, model, stop, &execution.program)
    };
    let mut session = Session::with_factory(path, &model, stop, &acquire)?;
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
        let execution = Execution::host(|_, _| Err(pdf::Decode::Failed));
        queue.add(b, Change::Import(1, 0), &execution);
        for i in 1..=1025 {
            queue.add(a, Change::Paper(ReferenceId(i)), &execution);
        }
        assert_eq!(queue.len(), 2);
        assert!(
            queue
                .groups
                .iter()
                .any(|g| g.path == a && g.changes.contains(&Change::Reconcile(0)))
        );
        assert!(
            queue
                .groups
                .iter()
                .any(|g| g.path == b && g.changes.contains(&Change::Import(1, 0)))
        );
    }

    #[test]
    fn sharing_a_decoder_does_not_merge_different_inference_workers() {
        let decode: Arc<Decoder> = Arc::new(|_, _| Err(pdf::Decode::Stopped));
        let first = Execution::new(WorkerProgram::default(), decode.clone());
        let second = Execution::new(WorkerProgram::unavailable(), decode);
        let path = Path::new("a");
        let mut queue = Pending::default();
        for execution in [first.clone(), first, second] {
            queue.add(path, Change::Reconcile(0), &execution);
        }
        assert_eq!(queue.len(), 2);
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
        let (mut again, resume) = Batch::claim(&path, true)?.ok_or("resume")?;
        assert!(resume);
        again.error = Some("model");
        again.finish(&path);
        let usage = super::super::settings(&path)?.usage;
        assert!(usage.pending);
        assert_eq!(usage.failure, "model");
        let (last, resume) = Batch::claim(&path, true)?.ok_or("retry")?;
        assert!(resume);
        last.finish(&path);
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
        let (mut job, resume) = Batch::claim(&path, true)?.ok_or("import receipt")?;
        assert!(!resume);
        assert_eq!(job.imports.batches().collect::<Vec<_>>(), [receipt.batch]);
        job.error = Some("model");
        job.finish(&path);

        // Even an immediate cancellation must preserve the durable import.
        let execution = Execution::host(|_, _| Err(pdf::Decode::Stopped));
        let foreground = foreground();
        execution.enqueue(&path, Change::Import(receipt.batch, -1));
        execution.cancel(&path);
        drop(foreground);
        let start = Instant::now();
        while super::super::settings(&path)?.usage.failure != "cancelled" {
            if start.elapsed() > Duration::from_secs(10) {
                return Err("cancelled import was not preserved".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(PendingIndex::read(&path)?.batches().len(), 1);
        let (job, resume) = Batch::claim(&path, true)?.ok_or("retry import")?;
        assert!(resume);
        job.finish(&path);
        assert_eq!(PendingIndex::read(&path)?.batches().len(), 0);
        assert!(Batch::claim(&path, true)?.is_none());
        Ok(())
    }
}
