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
