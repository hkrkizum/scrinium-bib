//! Bounded execution for a single measurement, including its subprocesses.
use crate::error::Result;
use std::{
    io::{Read, Seek},
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

struct Group(Child);

impl Group {
    // Observe the leader without reaping it, so the PGID cannot be reused
    // before we clean up helpers abandoned on an internal timeout.
    #[cfg(all(target_os = "linux", not(target_env = "uclibc")))]
    fn poll(&mut self) -> Result<Option<ExitStatus>> {
        use nix::{
            errno::Errno,
            sys::wait::{Id, WaitPidFlag as Flag, WaitStatus, waitid},
            unistd::Pid,
        };
        let pid = Pid::from_raw(self.0.id().try_into()?);
        match waitid(Id::Pid(pid), Flag::WEXITED | Flag::WNOHANG | Flag::WNOWAIT) {
            Ok(WaitStatus::StillAlive) | Err(Errno::EINTR) => Ok(None),
            Ok(_) => self.stop().map(Some),
            Err(e) => Err(e.into()),
        }
    }

    #[cfg(not(all(target_os = "linux", not(target_env = "uclibc"))))]
    fn poll(&mut self) -> Result<Option<ExitStatus>> {
        Ok(self.0.try_wait()?)
    }

    #[cfg(unix)]
    fn signal(&self, signal: nix::sys::signal::Signal) -> Result<()> {
        use nix::{errno::Errno, sys::signal::killpg, unistd::Pid};
        let pid = Pid::from_raw(self.0.id().try_into()?);
        match killpg(pid, signal) {
            Ok(()) | Err(Errno::ESRCH) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    fn cancel(&mut self) -> Result<()> {
        // nextest owns separate groups for running tests. Let it forward
        // cancellation and reap them before forcing the runner to exit.
        #[cfg(target_os = "linux")]
        for _ in 0..2 {
            self.signal(nix::sys::signal::Signal::SIGTERM)?;
            let grace = Instant::now() + Duration::from_secs(1);
            while Instant::now() < grace {
                if self.poll()?.is_some() {
                    return Ok(());
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
        self.stop()?;
        Ok(())
    }

    fn stop(&mut self) -> Result<ExitStatus> {
        #[cfg(unix)]
        self.signal(nix::sys::signal::Signal::SIGKILL)?;
        #[cfg(not(unix))]
        self.0.kill()?;
        Ok(self.0.wait()?)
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
        if let Some(status) = child.poll()? {
            break status;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            child.cancel()?;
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
