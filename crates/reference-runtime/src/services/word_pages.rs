//! The selected binary serves as the isolated WordCraft renderer.
//! Private pipes carry one immutable document, its page map and RGBA pages.
//! Publishing PDF uses a separate, one-shot process and no cached raster.
mod engine;
pub mod map;
mod stream;

pub use self::map::Atlas;
pub use super::child::WorkerProgram;
use super::child::{self, Managed};
use std::{
    io::{self, Read, Write},
    process::{Child, ChildStdin, ChildStdout},
    sync::{
        Arc, Mutex, TryLockError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub const FLAG: &str = "--docx-page-worker";
const LIMIT: usize = 64 * 1024 * 1024;
const POLL: Duration = Duration::from_millis(15);
const TIMEOUT: Duration = Duration::from_secs(45);

pub struct Page {
    pub count: usize,
    pub points: f32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub map: Arc<Atlas>,
}

pub fn worker() -> io::Result<()> {
    let mode = std::env::args_os()
        .nth(2)
        .and_then(|s| s.into_string().ok())
        .ok_or(io::ErrorKind::InvalidInput)?;
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    if mode == "stream" {
        return stream::serve(&mut input, &mut output);
    }
    let index = if mode == "pdf" {
        None
    } else {
        Some(mode.parse().map_err(|_| io::ErrorKind::InvalidInput)?)
    };
    let mut bytes = Vec::new();
    input.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    let document = engine::Layout::new(&bytes)?;
    drop(bytes);
    match index {
        Some(index) => document.write_page(index, false, engine::MAX_SIDE, &mut output),
        None => document.write_pdf(&mut output),
    }
}

struct Process {
    child: Managed,
    input: Option<ChildStdin>,
    output: ChildStdout,
    map: Option<Arc<Atlas>>,
}

impl Process {
    fn spawn(mode: &str, program: &WorkerProgram) -> io::Result<Self> {
        let mut command = program.command()?;
        command.args([FLAG, mode]);
        let (child, input, output) = child::spawn(command)?;
        Ok(Self {
            child,
            input: Some(input),
            output,
            map: None,
        })
    }

    fn page(
        &mut self,
        bytes: &[u8],
        index: usize,
        cancel: &AtomicBool,
        compact: bool,
        cap: u16,
    ) -> io::Result<Page> {
        let input = self.input.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
        guarded(&mut self.child.0, cancel, || {
            stream::request(
                input,
                &mut self.output,
                &mut self.map,
                bytes,
                index,
                compact,
                cap,
            )
        })
    }
}

// A blocked pipe cannot be cancelled by polling on its own thread. Keep
// ownership of the child with a watchdog until the full reply arrives.
fn guarded<T>(
    child: &mut Child,
    cancel: &AtomicBool,
    work: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    std::thread::scope(|scope| {
        let (tx, rx) = mpsc::channel::<()>();
        let guard = std::thread::Builder::new().spawn_scoped(scope, move || {
            let start = Instant::now();
            while matches!(rx.recv_timeout(POLL), Err(mpsc::RecvTimeoutError::Timeout)) {
                if cancel.load(Ordering::Acquire) || start.elapsed() >= TIMEOUT {
                    // Killing a child that exited during this check can fail.
                    // The shared process owner will always wait for it.
                    let _ = child.kill();
                    return Err(if cancel.load(Ordering::Acquire) {
                        io::ErrorKind::Interrupted
                    } else {
                        io::ErrorKind::TimedOut
                    });
                }
            }
            Ok(())
        })?;
        let result = work();
        drop(tx);
        guard.join().map_err(|_| io::ErrorKind::Other)??;
        result
    })
}

/// Share this handle across display and prefetch jobs for a single snapshot.
/// Each worker has a single bounded request in flight and is lazy on open.
pub struct Book {
    bytes: Vec<u8>,
    process: Mutex<Option<Process>>,
    program: WorkerProgram,
}

impl Book {
    /// Defer launching the selected page worker until the first request.
    pub fn with_program(bytes: Vec<u8>, program: WorkerProgram) -> Self {
        Self {
            bytes,
            program,
            process: Mutex::new(None),
        }
    }

    /// Render a high-resolution proof for the document exercise.
    #[cfg(debug_assertions)]
    pub fn page(&self, index: usize, cancel: &AtomicBool) -> io::Result<Page> {
        self.page_at(index, cancel, false)
    }

    /// Called on background threads only. A cancelled or failed worker is
    /// discarded so a retry cannot accidentally consume an earlier response.
    pub fn page_at(&self, index: usize, cancel: &AtomicBool, compact: bool) -> io::Result<Page> {
        self.sized(index, cancel, compact, engine::MAX_SIDE)
    }

    /// The cache can lower the long edge when many sheets share the screen.
    /// Coordinates remain in points, independent of the raster resolution.
    pub fn sized(
        &self,
        index: usize,
        cancel: &AtomicBool,
        compact: bool,
        cap: u16,
    ) -> io::Result<Page> {
        if self.bytes.len() > LIMIT {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut slot = loop {
            if cancel.load(Ordering::Acquire) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            match self.process.try_lock() {
                Ok(slot) => break slot,
                Err(TryLockError::WouldBlock) => std::thread::sleep(POLL),
                Err(TryLockError::Poisoned(_)) => return Err(io::ErrorKind::Other.into()),
            }
        };
        let process = match slot.as_mut() {
            Some(existing) => existing,
            None => slot.insert(Process::spawn("stream", &self.program)?),
        };
        let result = process.page(&self.bytes, index, cancel, compact, cap);
        if result.is_err() {
            *slot = None;
        }
        result
    }
}

// EOF only closes the pipe. Keep the same budget through process exit.
// On any error the Managed owner kills and reaps the child before returning.
fn wait_for_exit(child: &mut Managed, started: Instant, budget: Duration) -> io::Result<bool> {
    loop {
        let remaining = budget
            .checked_sub(started.elapsed())
            .ok_or(io::ErrorKind::TimedOut)?;
        if let Some(status) = child.0.try_wait()? {
            return Ok(status.success());
        }
        std::thread::sleep(remaining.min(POLL));
    }
}

/// Render once using the host-selected worker without retaining any pages.
pub fn pdf_with_program(bytes: Vec<u8>, program: &WorkerProgram) -> io::Result<Vec<u8>> {
    if bytes.len() > LIMIT {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    read_pdf(bytes, Process::spawn("pdf", program)?, TIMEOUT)
}

fn read_pdf(bytes: Vec<u8>, mut process: Process, budget: Duration) -> io::Result<Vec<u8>> {
    let started = Instant::now();
    let mut data = Vec::new();
    let mut input = process.input.take().ok_or(io::ErrorKind::BrokenPipe)?;
    guarded(&mut process.child.0, &AtomicBool::new(false), || {
        input.write_all(&bytes)?;
        drop(input);
        drop(bytes);
        (&mut process.output)
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut data)
    })?;
    if data.len() > LIMIT
        || !wait_for_exit(&mut process.child, started, budget)?
        || !data.starts_with(b"%PDF-")
        || !data.trim_ascii_end().ends_with(b"%%EOF")
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn closing_stdout_does_not_remove_the_worker_deadline() -> io::Result<()> {
        use std::process::Command;
        // Supply a complete PDF and EOF independently of the sleeping child.
        // The input and process lifetime use the real renderer transport.
        use std::os::fd::OwnedFd;
        let mut command = Command::new("sleep");
        command.arg("10");
        let (child, input, _) = child::spawn(command)?;
        #[cfg(target_os = "linux")]
        let pid = child.0.id();
        let (reader, mut writer) = io::pipe()?;
        writer.write_all(b"%PDF-1.7\n%%EOF\n")?;
        drop(writer);
        let process = Process {
            child,
            input: Some(input),
            output: ChildStdout::from(OwnedFd::from(reader)),
            map: None,
        };
        let start = Instant::now();
        let outcome = read_pdf(vec![1], process, Duration::from_millis(50));
        assert!(outcome.is_err_and(|e| e.kind() == io::ErrorKind::TimedOut));
        assert!(start.elapsed() < Duration::from_secs(5));
        #[cfg(target_os = "linux")]
        assert!(!std::path::Path::new(&format!("/proc/{pid}")).try_exists()?);
        let mut success = Managed(Command::new("true").spawn()?);
        assert!(wait_for_exit(
            &mut success,
            Instant::now(),
            Duration::from_secs(5)
        )?);
        Ok(())
    }

    #[test]
    fn failed_program_does_not_leave_a_book_busy_or_publish_a_pdf() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("worker");
        std::fs::write(&path, b"")?;
        let program = WorkerProgram::from_path(path)?;
        drop(root);
        let book = Book::with_program(vec![0], program.clone());
        let cancel = AtomicBool::new(false);
        for _ in 0..2 {
            let result = book.page_at(0, &cancel, false);
            assert!(result.is_err_and(|e| e.kind() == io::ErrorKind::NotFound));
            assert!(book.process.try_lock().is_ok_and(|s| s.is_none()));
        }
        assert!(
            pdf_with_program(vec![0], &program).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
        );
        Ok(())
    }

    #[test]
    fn cancellation_skips_spawn_even_if_a_prefetch_has_the_lock() {
        let book = Book::with_program(vec![0], WorkerProgram::unavailable());
        let _busy = book.process.lock();
        let result = book.page_at(0, &AtomicBool::new(true), false);
        assert!(result.is_err_and(|e| e.kind() == io::ErrorKind::Interrupted));
    }
}
