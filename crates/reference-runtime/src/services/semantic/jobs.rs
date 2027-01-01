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
        s.deferred.remove(path);
        s.start(path);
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
    fn has_changes(&self) -> bool {
        self.changes.iter().any(|c| *c != Change::Resume)
    }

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
    fn has_changes(&self, path: &Path) -> bool {
        self.groups
            .iter()
            .any(|g| g.path == path && g.has_changes())
    }
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.groups.iter().map(|g| g.changes.len()).sum()
    }
}

#[derive(Default)]
struct State {
    pending: Pending,
    // Preserve failed claims without spinning until a new commit or shutdown.
    deferred: BTreeSet<PathBuf>,
    failures: BTreeMap<PathBuf, &'static str>,
    running: bool,
    active: Option<Arc<AtomicBool>>,
    interactive: usize,
    touched: Option<Instant>,
}
impl State {
    fn start(&mut self, path: &Path) {
        if !self.running {
            self.running = std::thread::Builder::new()
                .name("index-updates".into())
                .spawn(drain)
                .is_ok();
            if !self.running {
                self.failures.insert(path.to_owned(), "worker");
            }
        }
    }
}
static QUEUE: std::sync::LazyLock<Mutex<State>> = std::sync::LazyLock::new(Mutex::default);
fn state() -> std::sync::MutexGuard<'static, State> {
    QUEUE.lock().unwrap_or_else(|p| p.into_inner())
}
/// Keep automatic work paused until the last guard from [`foreground`] drops.
///
/// ```compile_fail
/// drop(reference_runtime::services::semantic::jobs::Priority);
/// ```
///
/// ```compile_fail
/// drop(reference_runtime::services::semantic::jobs::Priority(()));
/// ```
#[must_use = "hold this guard for the duration of the foreground operation"]
pub struct Priority(());

/// Pause automatic indexing while interactive work is in progress.
pub fn foreground() -> Priority {
    let mut s = state();
    s.interactive += 1;
    if let Some(stop) = s.active.take() {
        stop.store(true, Ordering::Release);
    }
    Priority(())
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
    fn claim(
        path: &Path,
        startup: bool,
        current: Option<&Self>,
    ) -> Result<Option<(Self, bool)>, Failure> {
        let (status, revision) = Cache::review(path)?;
        if !super::index::parse(status)?.1.is_some_and(|m| m.automatic) {
            return Ok(None);
        }
        let mut cache = Cache::open(path)?;
        if !cache.matches(&revision) {
            return Err(Failure::Stale);
        }
        if let Some(batch) = current
            && cache.owns_update(&batch.ticket)?
        {
            return Ok(None);
        }
        let imports = PendingIndex::read(path)?;
        if startup && imports.batches().len() == 0 && !cache.needs_update()? {
            return Ok(None);
        }
        let ticket = cache.begin_update()?;
        // A model reinstall can clear an active marker, even for the same profile.
        let resume = current.is_some() || ticket.resume_required();
        Ok(Some((
            Self {
                cache,
                ticket,
                imports,
                error: current.and_then(|batch| batch.error),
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
// Only shutdown and the drain thread use these tickets. Always acquire them
// before the queue, and release the queue before doing any database I/O.
type Batches = BTreeMap<PathBuf, Batch>;
fn tickets() -> std::sync::MutexGuard<'static, Batches> {
    static TICKETS: Mutex<Batches> = Mutex::new(Batches::new());
    TICKETS.lock().unwrap_or_else(|p| p.into_inner())
}

/// Persist accepted updates without waiting for decoding, inference or idle.
pub(crate) fn persist_pending(libraries: &[PathBuf]) -> Result<(), Failure> {
    let mut batches = tickets();
    let paths = {
        let s = state();
        s.pending
            .groups
            .iter()
            .filter(|g| libraries.is_empty() || libraries.contains(&g.path))
            .filter(|g| g.has_changes() || batches.contains_key(&g.path))
            .map(|g| g.path.clone())
            .collect::<BTreeSet<_>>()
    };
    // One broken sidecar must not prevent recovery of another library.
    let mut result = Ok(());
    for path in paths {
        result = result.and(claim(&path, &mut batches));
    }
    result
}

fn claim(path: &Path, batches: &mut Batches) -> Result<(), Failure> {
    let current = batches.get(path);
    let startup = current.is_none() && !state().pending.has_changes(path);
    let result = Batch::claim(path, startup, current);
    let mut s = state();
    if result.is_ok() {
        s.deferred.remove(path);
        s.failures.remove(path);
    }
    let groups = &mut s.pending.groups;
    match result {
        Ok(None) if current.is_some() => s.start(path),
        Ok(None) if startup => groups.retain_mut(|g| {
            if g.path == path {
                g.changes.remove(&Change::Resume);
            }
            g.path != path || !g.changes.is_empty()
        }),
        Ok(None) => groups.retain(|g| g.path != path),
        Err(error) => {
            if current.is_none() {
                if s.pending.has_changes(path) {
                    s.deferred.insert(path.to_owned());
                } else {
                    s.pending.groups.retain(|g| g.path != path);
                }
            }
            s.failures.insert(path.to_owned(), category(&error));
            return Err(error);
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
                } else if !startup || batch.imports.batches().len() > 0 {
                    group.changes.remove(&Change::Resume);
                    for change in recovered {
                        group.add(change);
                    }
                }
            }
            // Only a new batch may discard empty startup groups. An existing
            // batch may have its last change out for decoding.
            if current.is_none() {
                groups.retain(|g| g.path != path || !g.changes.is_empty());
            }
            s.start(path);
            drop(s);
            batches.insert(path.to_owned(), batch);
        }
    }
    Ok(())
}

fn drain() {
    let idle = Duration::from_secs(1);
    loop {
        let mut batches = tickets();
        let mut s = state();
        // Claim all libraries before waiting for idle. Never hold the queue
        // mutex across database operations, decoder callbacks or inference.
        if let Some(group) = s
            .pending
            .groups
            .iter()
            .find(|g| !batches.contains_key(&g.path) && !s.deferred.contains(&g.path))
        {
            let path = group.path.clone();
            drop(s);
            // Claim failures are already visible through settings.
            let _ = claim(&path, &mut batches);
            continue;
        }
        if batches.is_empty() {
            s.running = false;
            return;
        }
        let busy = s.interactive != 0 || s.touched.is_some_and(|t| t.elapsed() < idle);
        let Some(index) = s.pending.groups.iter().position(|g| {
            batches.contains_key(&g.path) && (g.cancelled || (!busy && g.touched.elapsed() >= idle))
        }) else {
            drop(s);
            drop(batches);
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
        drop(batches);
        let next = update(&path, change, &stop, &execution);
        let mut batches = tickets();
        let mut s = state();
        let paused = s.active.take().is_none();
        // Shutdown can discard inactive groups, so locate this exact attempt.
        let groups = &mut s.pending.groups;
        let Some(mut group) = groups
            .iter()
            .position(|g| Arc::ptr_eq(&g.stop, &stop))
            .and_then(|index| groups.remove(index))
        else {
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
        // Retire the ticket before acknowledging it outside the lock. A
        // concurrent follow-up can claim a newer ticket that finish cannot clear.
        if !s.pending.contains(&path)
            && let Some(batch) = batches.remove(&path)
        {
            drop(s);
            drop(batches);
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
    type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

    fn automatic(path: &Path) -> Test<Cache> {
        SqliteStore::open(path)?;
        let mut model = super::super::Model::preset(0, path.parent().ok_or("directory")?)?;
        model.automatic = true;
        let mut cache = Cache::open(path)?;
        cache.activate(&model.generation()?, &serde_json::to_string(&model)?, &[])?;
        Ok(cache)
    }

    fn wait_for(ready: impl Fn() -> bool) -> Test {
        let start = Instant::now();
        while !ready() {
            if start.elapsed() > Duration::from_secs(10) {
                return Err("background claim timed out".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    #[test]
    fn a_later_commit_recovers_changes_from_a_failed_background_claim() -> Test {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library");
        let _pause = foreground();
        let execution = Execution::host(|_, _| Err(pdf::Decode::Stopped));
        let first = Change::Paper(ReferenceId(1));
        execution.enqueue(&path, first);
        wait_for(|| last_failure(&path) == Some("database"))?;
        let cache = automatic(&path)?;
        execution.enqueue(&path, Change::Paper(ReferenceId(2)));
        wait_for(|| cache.needs_update().is_ok_and(|pending| pending))?;
        assert!(state().pending.groups.iter().any(|g| {
            g.path == path
                && (g.changes.contains(&first) || g.changes.contains(&Change::Reconcile(0)))
        }));
        execution.cancel(&path);
        wait_for(|| !state().pending.contains(&path))
    }

    #[test]
    fn shutdown_revalidates_paused_tickets_after_reinstall_or_supersession() -> Test {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library");
        let mut cache = automatic(&path)?;
        let _pause = foreground();
        let execution = Execution::host(|_, _| Err(pdf::Decode::Stopped));
        execution.enqueue(&path, Change::Paper(ReferenceId(1)));
        wait_for(|| cache.needs_update().is_ok_and(|pending| pending))?;
        let profile = cache.active()?.ok_or("profile")?;
        let generation = cache.active_generation()?.ok_or("generation")?;
        cache.activate(&generation, &profile, &[])?;
        assert!(!cache.needs_update()?);
        persist_pending(std::slice::from_ref(&path))?;
        assert!(cache.needs_update()?);
        let other = cache.begin_update()?;
        cache.end_update(&other, None)?;
        assert!(!cache.needs_update()?);
        persist_pending(std::slice::from_ref(&path))?;
        assert!(cache.needs_update()?);
        let other = cache.begin_update()?;
        persist_pending(std::slice::from_ref(&path))?;
        cache.end_update(&other, None)?;
        assert!(cache.needs_update()?);
        cache.disable()?;
        persist_pending(std::slice::from_ref(&path))?;
        assert!(!cache.needs_update()?);
        execution.cancel(&path);
        wait_for(|| !state().pending.contains(&path))
    }

    #[test]
    fn nested_guards_hold_priority_until_each_is_released() {
        let first = foreground();
        let second = foreground();
        // Other tests can have interactive work of their own.
        assert!(state().interactive >= 2);
        drop(first);
        assert!(state().interactive >= 1);
        let released = Instant::now();
        drop(second);
        assert!(state().touched.is_some_and(|t| t >= released));
    }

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
        assert!(Batch::claim(&path, true, None)?.is_none());
        let mut model = super::super::Model::preset(0, dir.path())?;
        model.automatic = true;
        let mut cache = Cache::open(&path)?;
        cache.activate(&model.generation()?, &serde_json::to_string(&model)?, &[])?;
        assert!(Batch::claim(&path, true, None)?.is_none());
        let (first, resume) = Batch::claim(&path, false, None)?.ok_or("new")?;
        assert!(!resume);
        drop(first);
        let (mut again, resume) = Batch::claim(&path, true, None)?.ok_or("resume")?;
        assert!(resume);
        again.error = Some("model");
        again.finish(&path);
        let usage = super::super::settings(&path)?.usage;
        assert!(usage.pending);
        assert_eq!(usage.failure, "model");
        let (last, resume) = Batch::claim(&path, true, None)?.ok_or("retry")?;
        assert!(resume);
        last.finish(&path);
        assert!(Batch::claim(&path, true, None)?.is_none());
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
        let (mut job, resume) = Batch::claim(&path, true, None)?.ok_or("import receipt")?;
        assert!(!resume);
        assert_eq!(job.imports.batches().collect::<Vec<_>>(), [receipt.batch]);
        job.error = Some("model");
        job.finish(&path);

        // A completion already in flight must not clear the next marker,
        // even when the new import is immediately cancelled during shutdown.
        let previous = cache.begin_update()?;
        let execution = Execution::host(|_, _| Err(pdf::Decode::Stopped));
        let foreground = foreground();
        execution.enqueue(&path, Change::Import(receipt.batch, -1));
        execution.cancel(&path);
        persist_pending(std::slice::from_ref(&path))?;
        cache.end_update(&previous, None)?;
        assert!(cache.needs_update()?);
        drop(foreground);
        wait_for(|| super::super::settings(&path).is_ok_and(|s| s.usage.failure == "cancelled"))?;
        assert_eq!(PendingIndex::read(&path)?.batches().len(), 1);
        let (job, resume) = Batch::claim(&path, true, None)?.ok_or("retry import")?;
        assert!(resume);
        job.finish(&path);
        assert_eq!(PendingIndex::read(&path)?.batches().len(), 0);
        assert!(Batch::claim(&path, true, None)?.is_none());
        Ok(())
    }
}
