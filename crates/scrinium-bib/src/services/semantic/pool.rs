//! Lease a single verified encoder. Only a successful request may return it.
use super::{
    Model,
    engine::{Encoder, Worker},
};
use crate::services::child::WorkerProgram;
use std::{
    path::Path,
    sync::{
        Mutex, MutexGuard, TryLockError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

const TTL: u64 = 30;
#[derive(PartialEq)]
pub(super) struct Key {
    library: String,
    profile: String,
    stamps: [(u64, SystemTime); 2],
    python: std::path::PathBuf,
    program: WorkerProgram,
}
impl Key {
    pub(super) fn new(path: &Path, m: &Model, program: &WorkerProgram) -> Result<Self, String> {
        let stamp = |file: &Path| -> Result<_, String> {
            let meta = file.metadata().map_err(|e| e.to_string())?;
            Ok((meta.len(), meta.modified().map_err(|e| e.to_string())?))
        };
        Ok(Self {
            library: reference_storage::SqliteStore::retention_identity(path)
                .map_err(|e| e.to_string())?,
            profile: serde_json::to_string(m).map_err(|e| e.to_string())?,
            program: program.clone(),
            stamps: [stamp(&m.model)?, stamp(&m.tokenizer)?],
            python: std::env::var_os("SCRINIUM_EMBEDDING_PYTHON")
                .map(std::path::PathBuf::from)
                .unwrap_or_default(),
        })
    }
}
pub(super) fn valid(a: &Key, b: &Key, secs: u64) -> bool {
    secs < TTL && a == b
}
struct Idle {
    key: Key,
    worker: Worker,
    since: Instant,
}
static IDLE: Mutex<Option<Idle>> = Mutex::new(None);
static BUSY: Mutex<()> = Mutex::new(());
static EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
pub(super) fn idle_pid() -> Option<u32> {
    IDLE.lock().ok()?.as_mut()?.worker.pid()
}

pub(super) fn clear() {
    let mut slot = IDLE.lock().unwrap_or_else(|p| p.into_inner());
    EPOCH.fetch_add(1, Ordering::AcqRel);
    drop(slot.take());
}

pub(super) struct Lease {
    key: Key,
    worker: Worker,
    epoch: u64,
    _guard: MutexGuard<'static, ()>,
}
impl Lease {
    pub(super) fn acquire(path: &Path, m: &Model, stop: &AtomicBool) -> Result<Self, String> {
        Self::acquire_with(path, m, stop, &WorkerProgram::default())
    }

    pub(super) fn acquire_with(
        path: &Path,
        m: &Model,
        stop: &AtomicBool,
        program: &WorkerProgram,
    ) -> Result<Self, String> {
        let guard = loop {
            if stop.load(Ordering::Acquire) {
                return Err("Stopped".into());
            }
            match BUSY.try_lock() {
                Ok(g) => break g,
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(15)),
                Err(TryLockError::Poisoned(e)) => break e.into_inner(),
            }
        };
        let epoch = EPOCH.load(Ordering::Acquire);
        let key = Key::new(path, m, program)?;
        let mut idle = IDLE.lock().unwrap_or_else(|p| p.into_inner()).take();
        let ready = idle.as_mut().is_some_and(|old| {
            valid(&key, &old.key, old.since.elapsed().as_secs()) && old.worker.alive()
        });
        let worker = match idle {
            Some(old) if ready => old.worker,
            other => {
                drop(other);
                Worker::start(m, stop, program)?
            }
        };
        Ok(Self {
            key,
            worker,
            epoch,
            _guard: guard,
        })
    }
    pub(super) fn peak(&self) -> u64 {
        self.worker.peak_mib()
    }
    pub(super) fn park(self) {
        let mut slot = IDLE.lock().unwrap_or_else(|p| p.into_inner());
        if self.epoch != EPOCH.load(Ordering::Acquire) {
            return;
        }
        let since = Instant::now();
        *slot = Some(Idle {
            key: self.key,
            worker: self.worker,
            since,
        });
        // One timer per idle interval, independent of the number of searches.
        static TIMER: AtomicBool = AtomicBool::new(false);
        if !TIMER.swap(true, Ordering::AcqRel)
            && std::thread::Builder::new()
                .name("embedding-idle".into())
                .spawn(|| {
                    let ttl = Duration::from_secs(TTL);
                    let mut wait = ttl;
                    loop {
                        std::thread::sleep(wait);
                        let mut slot = IDLE.lock().unwrap_or_else(|p| p.into_inner());
                        if let Some(idle) = slot.as_ref()
                            && let Some(left) = ttl.checked_sub(idle.since.elapsed())
                        {
                            wait = left;
                            continue;
                        }
                        drop(slot.take());
                        TIMER.store(false, Ordering::Release);
                        return;
                    }
                })
                .is_err()
        {
            TIMER.store(false, Ordering::Release);
            drop(slot.take());
        }
    }
}
impl Encoder for Lease {
    fn park(self) {
        Lease::park(self);
    }

    fn encode(&mut self, texts: &[String], stop: &AtomicBool) -> Result<Vec<Vec<f32>>, String> {
        self.worker.encode(texts, stop)
    }
}
