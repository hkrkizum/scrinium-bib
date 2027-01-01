//! Bounded execution for a single measurement, including its subprocesses.
use crate::error::Result;
use std::{
    io::{Read, Seek},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

struct Group(Child);

impl Group {
    fn stop(&mut self) -> Result<()> {
        #[cfg(unix)]
        {
            use nix::{
                errno::Errno,
                sys::signal::{Signal, killpg},
                unistd::Pid,
            };
            let pid = Pid::from_raw(i32::try_from(self.0.id())?);
            match killpg(pid, Signal::SIGKILL) {
                Ok(()) | Err(Errno::ESRCH) => (),
                Err(e) => return Err(e.into()),
            }
        }
        #[cfg(not(unix))]
        self.0.kill()?;
        self.0.wait()?;
        Ok(())
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_)))
            && let Err(error) = self.stop()
        {
            eprintln!("Cannot reclaim measurement process: {error}");
        }
    }
}

/// Bound output buffering on long runs and keep diagnostics out of public logs.
pub(crate) fn execute(
    command: &mut Command,
    deadline: Instant,
    include_stderr: bool,
) -> Result<String> {
    if Instant::now() >= deadline {
        return Err("time_limit".into());
    }
    let stdout = tempfile::tempfile()?;
    let stderr = tempfile::tempfile()?;
    command
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command
            .process_group(0)
            .env("SCRINIUM_QA_SUPERVISOR", std::process::id().to_string());
    }
    let mut child = Group(command.spawn()?);
    let status = loop {
        if let Some(status) = child.0.try_wait()? {
            break status;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            child.stop()?;
            return Err("time_limit".into());
        }
        thread::sleep(remaining.min(Duration::from_millis(20)));
    };
    let read = |mut file: std::fs::File| -> Result<String> {
        file.rewind()?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    let output = read(stdout)?;
    if status.success() && !include_stderr {
        return Ok(output);
    }
    let diagnostics = read(stderr)?;
    if !status.success() {
        let failure = status.code().is_none()
            || [
                "AssertionError",
                "unexpected ",
                " FAIL ",
                "panicked at",
                "failed, ",
                "Incomplete selection",
                "Repeated render differs",
            ]
            .iter()
            .any(|hint| output.contains(hint) || diagnostics.contains(hint));
        return Err(if failure {
            "operation_failed"
        } else {
            "command_error"
        }
        .into());
    }
    Ok(format!("{output}\n{diagnostics}"))
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
