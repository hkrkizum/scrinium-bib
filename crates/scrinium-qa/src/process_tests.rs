use super::*;
use std::process::Command;
use std::time::{Duration, Instant};

#[test]
fn capture_separates_stderr_and_classifies_nonzero_exit() -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let result = execute(
        Command::new("nu").args([
            "--no-config-file",
            "-c",
            "print 42; print --stderr shutdown",
        ]),
        deadline,
        false,
    )?;
    assert_eq!(result.trim(), "42");
    let failed = execute(
        Command::new("nu").args([
            "--no-config-file",
            "-c",
            "print --stderr 'AssertionError: private'; exit 1",
        ]),
        deadline,
        false,
    );
    assert!(failed.is_err_and(|e| e.to_string() == "operation_failed"));
    Ok(())
}

#[test]
fn an_expired_budget_cannot_start_a_child_and_deadlines_stop_the_whole_group() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let marker = temp.path().join("ran");
    assert!(execute(Command::new("touch").arg(&marker), Instant::now(), false).is_err());
    assert!(!marker.exists());
    let deadline = Instant::now() + Duration::from_millis(200);
    let expired = execute(Command::new("sleep").arg("30"), deadline, false);
    assert!(expired.is_err_and(|e| e.to_string() == "time_limit"));
    assert!(deadline.elapsed() < Duration::from_secs(5));
    Ok(())
}

#[cfg(unix)]
#[test]
fn measurement_process_receives_its_group_owners_pid() -> Result<()> {
    let output = execute(
        Command::new("printenv").arg("SCRINIUM_QA_SUPERVISOR"),
        Instant::now() + Duration::from_secs(5),
        false,
    )?;
    assert_eq!(output.trim(), std::process::id().to_string());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn a_failed_leader_cannot_leave_a_live_helper_behind() -> Result<()> {
    use std::os::{
        fd::OwnedFd,
        unix::net::{UnixListener, UnixStream},
    };
    const SOCKET: &str = "SCRINIUM_TEST_HELPER_SOCKET";
    if let Some(socket) = std::env::var_os(SOCKET) {
        let connection = UnixStream::connect(socket)?;
        let _helper = Command::new("sleep")
            .arg("5")
            .stdout(Stdio::from(OwnedFd::from(connection)))
            .spawn()?;
        // Emulate a command abandoning its X server after an internal error.
        std::process::exit(2);
    }
    let temp = tempfile::tempdir()?;
    let socket = temp.path().join("helper.sock");
    let listener = UnixListener::bind(&socket)?;
    let result = execute(
        Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "process::tests::a_failed_leader_cannot_leave_a_live_helper_behind",
            ])
            .env(SOCKET, &socket),
        Instant::now() + Duration::from_secs(5),
        false,
    );
    assert!(result.is_err_and(|e| e.to_string() == "command_error"));
    listener.set_nonblocking(true)?;
    let (mut reader, _) = listener.accept()?;
    reader.set_read_timeout(Some(Duration::from_secs(1)))?;
    assert_eq!(reader.read(&mut [0])?, 0);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn deadline_lets_a_runner_reap_a_test_in_a_separate_group() -> Result<()> {
    use nix::sys::signal::{SigSet, Signal};
    use std::os::unix::process::CommandExt;

    const MARKER: &str = "SCRINIUM_TEST_RUNNER_MARKER";
    let mut term = SigSet::empty();
    term.add(Signal::SIGTERM);
    if let Some(marker) = std::env::var_os(MARKER) {
        let mut test = Command::new("sleep").arg("5").process_group(0).spawn()?;
        std::fs::write(&marker, "running")?;
        // Emulate nextest forwarding cancellation to its own test group.
        term.wait()?;
        thread::sleep(Duration::from_millis(50));
        test.kill()?;
        test.wait()?;
        std::fs::write(marker, "reaped")?;
        return Ok(());
    }

    let temp = tempfile::tempdir()?;
    let marker = temp.path().join("test");
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args([
            "--exact",
            "process::tests::deadline_lets_a_runner_reap_a_test_in_a_separate_group",
        ])
        .env(MARKER, &marker);
    // The exec'd test harness inherits this mask in all its threads.
    let saved = SigSet::thread_get_mask()?;
    term.thread_block()?;
    let result = execute(&mut command, Instant::now() + Duration::from_secs(1), true);
    saved.thread_set_mask()?;
    assert!(result.is_err_and(|e| e.to_string() == "time_limit"));
    assert_eq!(std::fs::read_to_string(marker)?, "reaped");
    Ok(())
}
