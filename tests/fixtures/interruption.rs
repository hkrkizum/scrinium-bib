//! Re-run just the current test in its own process. A distinct status proves
//! the child reached the requested boundary and skipped Rust destructors.
use std::{env, io, path::Path, process};

const SITE: &str = "SCRINIUM_TEST_INTERRUPTION";
const EXIT: i32 = 76;

pub(super) fn child() -> bool {
    env::var_os(SITE).is_some()
}

pub(super) fn stop_at(site: &str) {
    if env::var_os(SITE).is_some_and(|chosen| chosen == site) {
        process::exit(EXIT);
    }
}

pub(super) fn interrupt(root: &Path, site: &str) -> io::Result<()> {
    let thread = std::thread::current();
    let test = thread.name().ok_or(io::ErrorKind::InvalidInput)?;
    let status = process::Command::new(env::current_exe()?)
        .args(["--exact", test, "--nocapture"])
        .current_dir(root)
        .env(SITE, site)
        .status()?;
    assert_eq!(status.code(), Some(EXIT), "{test} missed {site}");
    Ok(())
}
