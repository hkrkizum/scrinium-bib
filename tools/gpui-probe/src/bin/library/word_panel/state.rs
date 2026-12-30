//! An in-flight preview never authorizes a write after a policy or source change.

use std::{
    io,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    #[default]
    Auto,
    Hold,
    Manual,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trigger {
    Poll,
    Changed,
    Refresh,
}

#[derive(Default, PartialEq, Eq)]
enum Change {
    #[default]
    Clean,
    Settling,
    Ready,
}

#[derive(Default)]
pub(crate) struct Session {
    pub(crate) mode: Mode,
    pub(crate) current: bool,
    previous: Mode,
    generation: u64,
    pending: bool,
    cancelled: Arc<AtomicBool>,
    change: Change,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop_poll();
    }
}

impl Session {
    /// A cancellation flag belongs to one read only. A new read never
    /// clears the old flag, even if it starts before the old task returns.
    pub(crate) fn cancellation(&self) -> Arc<AtomicBool> {
        self.cancelled.clone()
    }

    // Keep the selected comparison stable while choosing a destination.
    pub(crate) fn stop_poll(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        self.pending = false;
    }

    pub(crate) fn invalidate(&mut self) {
        self.current = false;
        self.change = Change::Clean;
        self.stop_poll();
    }

    /// Skip any remaining work at the next safe checkpoint. Retain the
    /// pending slot until then so rapid saves cannot start overlapping reads.
    pub(crate) fn changed_on_disk(&mut self) {
        if self.mode == Mode::Auto {
            self.cancelled.store(true, Ordering::Release);
            self.current = false;
            self.change = Change::Settling;
        }
    }

    /// The debounce interval has elapsed since the most recent save.
    pub(crate) fn settled(&mut self) {
        if self.change == Change::Settling {
            self.change = Change::Ready;
        }
    }

    /// A fresh read can start once both the timer and the previous read finish.
    pub(crate) fn due(&self) -> bool {
        self.change == Change::Ready && !self.pending
    }

    pub(crate) fn select(&mut self, mode: Mode) {
        if self.mode == Mode::Hold || self.mode == mode {
            return;
        }
        self.previous = self.mode;
        self.mode = mode;
        self.invalidate();
    }

    pub(crate) fn resume(&mut self) {
        if self.mode == Mode::Hold {
            self.mode = self.previous;
        }
    }

    pub(crate) fn begin(&mut self, why: Trigger) -> Option<u64> {
        if self.mode == Mode::Hold {
            return None;
        }
        if why != Trigger::Poll {
            self.invalidate();
        }
        if self.pending
            || self.change == Change::Settling
            || (self.mode == Mode::Manual && why != Trigger::Refresh)
        {
            return None;
        }
        self.change = Change::Clean;
        self.generation += 1;
        self.cancelled = Arc::default();
        self.pending = true;
        Some(self.generation)
    }

    pub(crate) fn finish(&mut self, ticket: u64, valid: bool) -> bool {
        if !self.pending || self.generation != ticket {
            return false;
        }
        self.pending = false;
        if self.change != Change::Clean {
            return false;
        }
        self.current = valid;
        true
    }
}

// Check the user-selected path before publishing. The manuscript backend also
// enforces no replacement atomically in case of a race after this check.
pub(crate) fn fresh(input: &Path, dest: &Path, extension: &str) -> io::Result<()> {
    if input == dest
        || !dest.is_absolute()
        || !dest
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(extension))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    match dest.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
