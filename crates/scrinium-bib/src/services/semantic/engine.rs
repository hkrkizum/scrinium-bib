//! The executable ships a fixed worker program. Model files are data only.
//! Leases own the process and pipes. Failed requests drop their worker.
use super::model::{Model, unit};
use serde::Deserialize;
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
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

pub(super) fn check_vectors(
    rows: Vec<Vec<f32>>,
    n: usize,
    dimension: usize,
) -> Result<Vec<Vec<f32>>, String> {
    if n == 0 || rows.len() != n || rows.iter().any(|v| !unit(v, dimension)) {
        return Err("Invalid embedding shape, norm or value".into());
    }
    Ok(rows)
}

#[derive(Deserialize)]
struct Response {
    ready: Option<bool>,
    backend: Option<String>,
    peak_mib: Option<u64>,
    vectors: Option<Vec<Vec<f32>>>,
    error: Option<String>,
}

pub(super) struct Worker {
    child: Child,
    input: ChildStdin,
    output: Receiver<String>,
    dimension: usize,
    batch: usize,
    pub peak_mib: u64,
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

// Only the test harness may replace its own executable with a trusted build.
#[cfg(test)]
thread_local! {
    pub(super) static CANDIDATE: std::cell::OnceCell<PathBuf> = const { std::cell::OnceCell::new() };
}

pub(super) fn command(m: &Model) -> Result<Command, String> {
    if m.candle || m.rten {
        let executable = std::env::current_exe().map_err(|e| e.to_string())?;
        #[cfg(test)]
        let executable = CANDIDATE
            .with(|cell| cell.get().cloned())
            .filter(|_| m.rten)
            .unwrap_or(executable);
        let mut cmd = Command::new(executable);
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
    pub(super) fn pid(&self) -> u32 {
        self.child.id()
    }

    pub(super) fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
    pub fn start(m: &Model, stop: &AtomicBool) -> Result<Self, String> {
        m.validate()?;
        if stop.load(Ordering::Acquire) {
            return Err("Stopped".into());
        }
        if !m.model.is_file() || !m.tokenizer.is_file() {
            return Err("Missing model weights or tokenizer.json".into());
        }
        let mut cmd = command(m)?;
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut child = cmd
            .env("OPENBLAS_NUM_THREADS", "1")
            .env("OMP_NUM_THREADS", m.threads.to_string())
            .env("TOKENIZERS_PARALLELISM", "false")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let input = child.stdin.take().ok_or("No stdin")?;
        let stdout = child.stdout.take().ok_or("No stdout")?;
        let (tx, output) = mpsc::sync_channel(1);
        let mut worker = Self {
            child,
            input,
            output,
            dimension: m.dimension,
            batch: m.request_limit(),
            peak_mib: 0,
        };
        std::thread::Builder::new()
            .name("embedding-response".into())
            .spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let ready = worker.send(&serde_json::to_value(m).map_err(|e| e.to_string())?, stop)?;
        let expected = m.backend();
        if ready.ready != Some(true) || ready.backend.as_deref() != Some(expected) {
            return Err("Embedding probe failed".into());
        }
        worker.peak_mib = ready.peak_mib.unwrap_or(0);
        Ok(worker)
    }

    fn send(&mut self, msg: &serde_json::Value, stop: &AtomicBool) -> Result<Response, String> {
        if stop.load(Ordering::Acquire) {
            return Err("Stopped".into());
        }
        writeln!(&mut self.input, "{msg}").map_err(|e| e.to_string())?;
        let before = Instant::now();
        loop {
            if stop.load(Ordering::Acquire) {
                return Err("Stopped".into());
            }
            match self.output.recv_timeout(Duration::from_millis(100)) {
                Ok(line) => {
                    let response: Response =
                        serde_json::from_str(&line).map_err(|e| e.to_string())?;
                    if let Some(reason) = response.error {
                        return Err(reason);
                    }
                    return Ok(response);
                }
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
impl Encoder for Worker {
    fn encode(&mut self, texts: &[String], stop: &AtomicBool) -> Result<Vec<Vec<f32>>, String> {
        if texts.is_empty() || texts.len() > self.batch {
            return Err("Invalid inference batch".into());
        }
        let res = self.send(&serde_json::json!({"texts":texts}), stop)?;
        check_vectors(
            res.vectors.ok_or("Missing vectors")?,
            texts.len(),
            self.dimension,
        )
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        // A failed probe or an interrupted ONNX call may have already exited.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_empty_or_incomplete_worker_responses() {
        assert!(check_vectors(vec![], 0, 384).is_err());
        assert!(check_vectors(vec![vec![1.]], 2, 1).is_err());
        assert!(check_vectors(vec![vec![f32::NAN]], 1, 1).is_err());
        assert!(check_vectors(vec![vec![1., 0.]], 1, 2).is_ok());
    }
}
