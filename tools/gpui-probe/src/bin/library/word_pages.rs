//! The desktop executable doubles as a short-lived, headless page worker.
//! Only anonymous handles cross the boundary, never document paths or project
//! credentials. A failed converter cannot unwind through GPUI.
mod engine;

use std::{
    io::{self, Read, Seek, Write},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub(crate) const FLAG: &str = "--docx-page-worker";
const LIMIT: u64 = 64 * 1024 * 1024;

pub(crate) struct Page {
    pub(crate) count: usize,
    pub(crate) points: f32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

pub(crate) fn worker() -> io::Result<()> {
    let mode = std::env::args_os()
        .nth(2)
        .and_then(|s| s.into_string().ok())
        .ok_or(io::ErrorKind::InvalidInput)?;
    let page = if mode == "pdf" {
        None
    } else {
        Some(mode.parse().map_err(|_| io::ErrorKind::InvalidInput)?)
    };
    let mut bytes = Vec::new();
    io::stdin().take(LIMIT + 1).read_to_end(&mut bytes)?;
    let rendered = engine::render(&bytes, page).map_err(|_| io::ErrorKind::InvalidData)?;
    io::stdout().lock().write_all(&rendered)
}

fn run(bytes: Vec<u8>, mode: &str, cancel: &AtomicBool) -> io::Result<Vec<u8>> {
    if cancel.load(Ordering::Acquire) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let mut stdin = tempfile::tempfile()?;
    stdin.write_all(&bytes)?;
    drop(bytes);
    stdin.rewind()?;
    let mut output = tempfile::tempfile()?;
    let mut command = Command::new(std::env::current_exe()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command
        .args([FLAG, mode])
        .stdin(Stdio::from(stdin))
        .stdout(Stdio::from(output.try_clone()?))
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err(io::ErrorKind::InvalidData.into()),
            Ok(None)
                if !cancel.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(45) =>
            {
                std::thread::sleep(Duration::from_millis(15));
            }
            _ => {
                // The worker can exit between polling and cancellation.
                let _ = child.kill();
                child.wait()?;
                return Err(io::ErrorKind::Interrupted.into());
            }
        }
    }
    output.rewind()?;
    let mut result = vec![];
    output.take(LIMIT + 1).read_to_end(&mut result)?;
    if result.len() as u64 > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(result)
}

pub(crate) fn pdf(bytes: Vec<u8>) -> io::Result<Vec<u8>> {
    let data = run(bytes, "pdf", &AtomicBool::new(false))?;
    if !data.starts_with(b"%PDF-") || !data.trim_ascii_end().ends_with(b"%%EOF") {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(data)
}

pub(crate) fn page(bytes: Vec<u8>, index: usize, cancel: &AtomicBool) -> io::Result<Page> {
    let mut data = run(bytes, &index.to_string(), cancel)?;
    let mut fields = [0u32; 4];
    let mut head = data.as_slice();
    for f in &mut fields {
        let mut part = [0u8; 4];
        head.read_exact(&mut part)?;
        *f = u32::from_le_bytes(part);
    }
    data.drain(..16);
    let [count, width, height, bits] = fields;
    Ok(Page {
        count: count as usize,
        points: f32::from_bits(bits),
        width,
        height,
        rgba: data,
    })
}
