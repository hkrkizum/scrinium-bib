//! Do not reap other test cases' children when using cargo test.
#![cfg(target_os="linux")]
use scrinium_e2e::environment::{worker,Result};
use std::process::Command;
    #[test]
    fn double_fork_is_reaped_in_the_private_worker() -> Result {
        worker(|| {
            let status = Command::new("setsid").args(["-f", "true"]).status()?;
            assert!(status.success());
            Ok(())
        })?;
        assert!(matches!(
            nix::sys::wait::waitpid(None, Some(nix::sys::wait::WaitPidFlag::WNOHANG)),
            Err(nix::errno::Errno::ECHILD)
        ));
        Ok(())
    }
