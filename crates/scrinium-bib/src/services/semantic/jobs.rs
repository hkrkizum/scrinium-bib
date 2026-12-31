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
    Failure, active,
    index::{Session, batches},
    pdf,
};
use reference_domain::ReferenceId;
use reference_storage::SqliteStore;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Change {
    Paper(ReferenceId),
    Attachment(ReferenceId),
    Import(i64, i64),
}
#[derive(Default)]
pub(super) struct Pending(BTreeSet<(PathBuf, Change)>);
impl Pending {
    pub(super) fn add(&mut self, path: &Path, change: Change) {
        // Only an optimization. Explicit searches always fill missing vectors.
        if self.0.len() < 1024 {
            self.0.insert((path.to_owned(), change));
        }
    }
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }
}
#[derive(Default)]
struct State {
    pending: Pending,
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
    }
}
fn drain(decode: pdf::Decoder) {
    loop {
        let (path, change) = {
            let mut s = state();
            if s.pending.0.is_empty() {
                s.running = false;
                return;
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
            let Some(job) = s.pending.0.pop_first() else {
                continue;
            };
            job
        };
        let next = update(&path, change, &PAUSE, decode);
        let mut s = state();
        if PAUSE.load(Ordering::Acquire) {
            s.pending.add(&path, change);
        } else if let Ok(Some(more)) = next {
            s.pending.add(&path, more);
        }
        // Unavailable files and model errors are retried by the next explicit search.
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
            super::precompute_pages(path, &ids, stop, |_| {}),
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
    session.worker.park();
    Ok(next)
}
