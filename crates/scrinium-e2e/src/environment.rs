//! Resource ownership and deadlines. Never inherit a user's desktop session.
use std::{
    env,
    ffi::OsStr,
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

/// Fallible assertion or operation in an isolated worker.
pub type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Fixed allocator configuration for diagnostic measurements only.
pub const ALLOCATOR_CONTROL: &str = "glibc.malloc.arena_max=2:glibc.malloc.trim_threshold=131072:glibc.malloc.mmap_threshold=131072";
/// Fresh home and XDG state for exactly one suite.
pub struct Profile(TempDir);

impl Profile {
    /// Construct an empty directory with an exclusive name.
    pub fn new() -> Result<Self> {
        Ok(Self(tempfile::tempdir()?))
    }
    /// Absolute root shared across launches within this profile.
    pub fn root(&self) -> &Path {
        self.0.path()
    }
    /// Restrict fixture settings to the private home, including missing paths.
    pub fn override_app(&self, cmd: &mut Command, overrides: &[(&str, &str)]) -> Result {
        for &(key, value) in overrides {
            match key {
                "SCRINIUM_CONFIG_DIR" | "SCRINIUM_PERF_TRACE" => {
                    let suffix = Path::new(value).strip_prefix(self.root())?;
                    let mut path = self.root().to_path_buf();
                    for part in suffix.components() {
                        if !matches!(part, std::path::Component::Normal(_)) {
                            return Err("invalid config path".into());
                        }
                        path.push(part);
                        if path.is_symlink() {
                            return Err("config symlink".into());
                        }
                    }
                }
                "GLIBC_TUNABLES" if value == ALLOCATOR_CONTROL => (),
                "SCRINIUM_TEST_NO_WATCH" if value == "1" => (),
                _ => return Err(format!("unapproved override {key}").into()),
            }
            cmd.env(key, value);
        }
        Ok(())
    }
    /// Only carry the dependencies of the pinned runtime into a child.
    pub fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let root = self.root();
        let mut cmd = Command::new(program);
        cmd.env_clear().current_dir(root).stdin(Stdio::null());
        for key in ["PATH", "LD_LIBRARY_PATH", "FONTCONFIG_FILE"] {
            if let Some(value) = env::var_os(key) {
                cmd.env(key, value);
            }
        }
        if let Some(value) = env::var_os("SCRINIUM_TEST_VULKAN") {
            cmd.env("VK_DRIVER_FILES", value);
        }
        cmd.env("HOME", root)
            .env("XDG_RUNTIME_DIR", root)
            .env("SCRINIUM_CONFIG_DIR", root.join("scrinium"))
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_CACHE_HOME", root.join("cache"))
            .env("XDG_STATE_HOME", root.join("state"))
            .env("XDG_DATA_HOME", root.join("data"))
            .env("XDG_SESSION_TYPE", "x11")
            .env("LC_ALL", "C.UTF-8")
            .env("LP_NUM_THREADS", "2")
            .env("MAGICK_THREAD_LIMIT", "1");
        cmd
    }
}

/// A deadline applies to the observation as well as to the polling delay.
pub fn until(label: &str, timeout: Duration, mut observe: impl FnMut() -> Result<bool>) -> Result {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if observe().map_err(|e| format!("{label}: {e}"))? && start.elapsed() <= timeout {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100).min(timeout.saturating_sub(start.elapsed())));
    }
    Err(format!("{label}: timeout after {timeout:?}, expected true, observed false or late").into())
}

/// A bounded child. Cleanup never counts as an observed clean exit.
pub struct Owned {
    child: Child,
    label: String,
    #[cfg(unix)]
    owns_group: bool,
}

impl Owned {
    /// A supervised suite inherits its deadline group down to the last helper.
    /// Standalone commands have a separate group owned by this handle.
    pub fn spawn(command: &mut Command) -> Result<Self> {
        #[cfg(unix)]
        let owns_group = {
            use nix::unistd::{getpgrp, getpid, getppid};
            // Only the group leader launched by the named supervisor shares
            // its group. An inherited environment variable alone is insufficient.
            let supervised = getpgrp() == getpid()
                && env::var("SCRINIUM_QA_SUPERVISOR").is_ok_and(|id| id == getppid().to_string());
            if !supervised {
                std::os::unix::process::CommandExt::process_group(command, 0);
            }
            !supervised
        };
        let label = command.get_program().to_string_lossy().into_owned();
        let child = command.spawn().map_err(|e| format!("spawn {label}: {e}"))?;
        Ok(Self {
            child,
            label,
            #[cfg(unix)]
            owns_group,
        })
    }
    /// Transfer ownership of piped input to the protocol driver.
    pub fn take_stdin(&mut self) -> Result<std::process::ChildStdin> {
        self.child
            .stdin
            .take()
            .ok_or_else(|| "child input not piped".into())
    }
    /// Transfer ownership of piped output to the protocol driver.
    pub fn take_stdout(&mut self) -> Result<std::process::ChildStdout> {
        self.child
            .stdout
            .take()
            .ok_or_else(|| "child output not piped".into())
    }
    /// Close stdin to let the X server wrapper release its lease.
    pub fn release_input(&mut self) {
        self.child.stdin.take();
    }
    /// Deliberate unexpected exit in a fault-injection scenario.
    pub fn interrupt(&mut self) -> Result {
        Ok(self.child.kill()?)
    }
    /// Identifier used for ownership checks and resource measurements.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }
    /// Reject early exit, including an unexpected exit with status zero.
    pub fn alive(&mut self) -> Result {
        if let Some(status) = self.poll()? {
            return Err(format!("{}: expected running, observed {status}", self.label).into());
        }
        Ok(())
    }
    /// Non-blocking observation for external monitoring.
    pub fn poll(&mut self) -> Result<Option<ExitStatus>> {
        #[cfg(all(target_os = "linux", not(target_env = "uclibc")))]
        if self.owns_group {
            use nix::{
                errno::Errno,
                sys::wait::{Id, WaitPidFlag as Flag, WaitStatus, waitid},
                unistd::Pid,
            };
            // Hold the exited leader's PID until any orphaned helpers have
            // been signalled. Reaping it first would allow PGID reuse.
            let pid = Pid::from_raw(self.pid().try_into()?);
            match waitid(Id::Pid(pid), Flag::WEXITED | Flag::WNOHANG | Flag::WNOWAIT) {
                Ok(WaitStatus::StillAlive) | Err(Errno::EINTR) => return Ok(None),
                Ok(_) => self.kill_group()?,
                Err(e) => return Err(e.into()),
            }
        }
        let status = self.child.try_wait()?;
        #[cfg(unix)]
        if status.is_some() {
            self.owns_group = false;
        }
        Ok(status)
    }
    #[cfg(unix)]
    fn kill_group(&self) -> Result {
        use nix::{
            errno::Errno,
            sys::signal::{Signal, killpg},
            unistd::Pid,
        };
        let pid = Pid::from_raw(self.pid().try_into()?);
        match killpg(pid, Signal::SIGKILL) {
            Ok(()) | Err(Errno::ESRCH) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
    /// Wait only for the supplied duration, preserving nonzero exit codes.
    pub fn wait(&mut self, timeout: Duration) -> Result<ExitStatus> {
        let start = Instant::now();
        loop {
            if let Some(status) = self.poll()? {
                return Ok(status);
            }
            if start.elapsed() >= timeout {
                return Err(format!("{}: timeout after {timeout:?}", self.label).into());
            }
            thread::sleep(Duration::from_millis(2));
        }
    }
    /// Require a successful exit before teardown.
    pub fn close(&mut self, timeout: Duration) -> Result {
        let status = self.wait(timeout)?;
        if !status.success() {
            return Err(format!("{}: expected exit 0, observed {status}", self.label).into());
        }
        Ok(())
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        #[cfg(unix)]
        if self.owns_group
            && let Err(error) = self.kill_group()
        {
            eprintln!("stop {}: {error}", self.label);
        }
        if matches!(self.child.try_wait(), Ok(Some(_))) {
            return;
        }
        // Also cover non-Unix hosts and a concurrent natural exit.
        let _ = self.child.kill();
        if let Err(e) = self.child.wait() {
            eprintln!("reap {}: {e}", self.label);
        }
    }
}

/// Run once in a dedicated suite process. Reap helpers orphaned by
/// xvfb-run's displayfd subshell, even under a container init that never waits.
pub fn worker(task: impl FnOnce() -> Result) -> Result {
    #[cfg(target_os = "linux")]
    nix::sys::prctl::set_child_subreaper(true)?;
    let outcome = task();
    #[cfg(target_os = "linux")]
    {
        use nix::{
            errno::Errno,
            sys::wait::{WaitPidFlag, WaitStatus, waitpid},
        };
        let drained = until(
            "all helper processes reaped",
            Duration::from_secs(3),
            || loop {
                match waitpid(None, Some(WaitPidFlag::WNOHANG)) {
                    Err(Errno::ECHILD) => return Ok(true),
                    Ok(WaitStatus::StillAlive) => return Ok(false),
                    Err(Errno::EINTR) | Ok(_) => continue,
                    Err(e) => return Err(e.into()),
                }
            },
        );
        if let Err(e) = drained {
            eprintln!("cleanup: {e}");
            return outcome.and(Err(e));
        }
    }
    outcome
}

#[cfg(all(test, unix))]
#[test]
fn supervised_workers_keep_helpers_in_the_deadline_group() -> Result {
    use nix::unistd::{Pid, getpgid, getpgrp, getpid};
    use std::os::unix::process::CommandExt;
    if env::var_os("SCRINIUM_TEST_GROUP_CHILD").is_some() {
        assert_eq!(getpgrp(), getpid());
        let helper = Owned::spawn(Command::new("sleep").arg("10"))?;
        assert_eq!(
            getpgid(Some(Pid::from_raw(helper.pid().try_into()?)))?,
            getpgrp()
        );
        return Ok(());
    }
    let status = Command::new(env::current_exe()?)
        .args([
            "--exact",
            "environment::supervised_workers_keep_helpers_in_the_deadline_group",
            "--nocapture",
        ])
        .process_group(0)
        .env("SCRINIUM_TEST_GROUP_CHILD", "1")
        .env("SCRINIUM_QA_SUPERVISOR", std::process::id().to_string())
        .status()?;
    assert!(status.success());
    Ok(())
}

#[cfg(all(test, target_os = "linux", not(target_env = "uclibc")))]
#[test]
fn standalone_wait_closes_helpers_abandoned_by_a_failed_suite() -> Result {
    use std::os::{fd::OwnedFd, unix::net::UnixStream};

    const CHILD: &str = "SCRINIUM_TEST_FAILED_SUITE";
    if env::var_os(CHILD).is_some() {
        let _server = Owned::spawn(Command::new("sleep").arg("5"))?;
        // A failed suite may exit before its X server is shut down.
        std::process::exit(2);
    }
    let (mut observer, writer) = UnixStream::pair()?;
    observer.set_read_timeout(Some(Duration::from_secs(1)))?;
    let mut suite = Owned::spawn(
        Command::new(env::current_exe()?)
            .args([
                "--exact",
                "environment::standalone_wait_closes_helpers_abandoned_by_a_failed_suite",
            ])
            .env(CHILD, "1")
            .env("SCRINIUM_QA_SUPERVISOR", std::process::id().to_string())
            .stdout(Stdio::from(OwnedFd::from(writer))),
    )?;
    let status = suite.wait(Duration::from_secs(5))?;
    assert_eq!(status.code(), Some(2));
    assert_eq!(suite.poll()?, Some(status));
    // The inherited socket only reaches EOF after the helper is gone.
    std::io::copy(&mut observer, &mut std::io::sink())?;
    Ok(())
}
