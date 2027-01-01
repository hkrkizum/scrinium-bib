//! The executable ships a fixed worker program. Model files are data only.
//! Leases own the process and pipes. Failed requests drop their worker.
use super::model::Model;
use crate::services::child::{self, Managed, WorkerProgram};
pub(super) use reference_inference::session::check_vectors;
use reference_inference::{Session, Transport};
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

pub(super) trait Encoder {
    // Only a completed session can return its healthy lease to the pool.
    fn park(self)
    where
        Self: Sized,
    {
    }

    fn encode(&mut self, texts: &[String], stop: &AtomicBool) -> Result<Vec<Vec<f32>>, String>;
}

pub(super) struct Worker(Session<Channel>);

struct Channel {
    child: Managed,
    input: mpsc::SyncSender<String>,
    output: Receiver<String>,
}

fn python() -> Result<PathBuf, String> {
    if let Some(py) = std::env::var_os("SCRINIUM_EMBEDDING_PYTHON") {
        let path = PathBuf::from(py);
        return (path.is_absolute() && path.is_file())
            .then_some(path)
            .ok_or_else(|| "Set SCRINIUM_EMBEDDING_PYTHON to an absolute executable path".into());
    }
    let name = if cfg!(windows) {
        "python.exe"
    } else {
        "python3"
    };
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|py| py.is_file())
        .ok_or_else(|| "Python not found. Set SCRINIUM_EMBEDDING_PYTHON".into())
}

pub(super) fn command(m: &Model, program: &WorkerProgram) -> Result<Command, String> {
    if m.candle || m.rten {
        let mut cmd = program.command().map_err(|e| e.to_string())?;
        cmd.arg(if m.rten {
            "--rten-worker"
        } else {
            "--candle-worker"
        })
        .env("RTEN_NUM_THREADS", m.threads.to_string())
        .env("RAYON_NUM_THREADS", m.threads.to_string());
        Ok(cmd)
    } else {
        let mut cmd = Command::new(python()?);
        cmd.args([
            "-I",
            "-B",
            "-u",
            "-c",
            include_str!("../../../embedding.py"),
        ]);
        Ok(cmd)
    }
}

impl Worker {
    #[cfg(test)]
    pub(super) fn pid(&mut self) -> Option<u32> {
        self.0.transport_mut().map(|channel| channel.child.0.id())
    }

    pub(super) fn alive(&mut self) -> bool {
        self.0
            .transport_mut()
            .is_some_and(|channel| matches!(channel.child.0.try_wait(), Ok(None)))
    }

    pub(super) fn peak_mib(&self) -> u64 {
        self.0.peak_mib()
    }

    pub(super) fn start(
        m: &Model,
        stop: &AtomicBool,
        program: &WorkerProgram,
    ) -> Result<Self, String> {
        Session::start(m, stop, |model| Channel::open(model, program)).map(Self)
    }
}

impl Encoder for Worker {
    fn encode(&mut self, texts: &[String], stop: &AtomicBool) -> Result<Vec<Vec<f32>>, String> {
        self.0.encode(texts, stop)
    }
}

impl Channel {
    fn open(m: &Model, program: &WorkerProgram) -> Result<Self, String> {
        if !m.model.is_file() || !m.tokenizer.is_file() {
            return Err("Missing model weights or tokenizer.json".into());
        }
        let mut cmd = command(m, program)?;
        cmd.env("OPENBLAS_NUM_THREADS", "1")
            .env("OMP_NUM_THREADS", m.threads.to_string())
            .env("TOKENIZERS_PARALLELISM", "false");
        let (child, mut stdin, stdout) =
            child::spawn(cmd).map_err(|_| super::error::WORKER_UNAVAILABLE.to_owned())?;
        // A worker that stops reading can fill the request pipe. Keep both
        // blocking operations on the same thread so the lease can always
        // observe cancellation and drop the child, closing both pipes.
        let (input, requests) = mpsc::sync_channel(1);
        let (tx, output) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("embedding-exchange".into())
            .spawn(move || {
                let mut replies = BufReader::new(stdout).lines();
                for request in requests {
                    if writeln!(stdin, "{request}").is_err() {
                        break;
                    }
                    let Some(Ok(reply)) = replies.next() else {
                        break;
                    };
                    if tx.send(reply).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            child,
            input,
            output,
        })
    }
}

impl Transport for Channel {
    fn exchange(&mut self, msg: &serde_json::Value, stop: &AtomicBool) -> Result<String, String> {
        self.input
            .try_send(msg.to_string())
            .map_err(|e| e.to_string())?;
        let before = Instant::now();
        loop {
            if stop.load(Ordering::Acquire) {
                return Err("Stopped".into());
            }
            match self.output.recv_timeout(Duration::from_millis(100)) {
                Ok(line) => return Ok(line),
                Err(RecvTimeoutError::Timeout) if before.elapsed() < Duration::from_secs(300) => {}
                _ => {
                    return Err(
                        "Offline inference stopped. Check the selected backend, memory and CPU."
                            .into(),
                    );
                }
            }
        }
    }
}
