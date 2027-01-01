//! Exactly one disposable worker per suite. A log is evidence only on success.
use crate::environment::{Owned, Result};
use std::{
    env,
    fs::{self, File},
    path::Path,
    process::Command,
    time::{Duration, Instant},
};
const SUITES: [&str; 2] = ["library", "manuscripts"];

/// The parallelism limit never selects a subset.
pub fn jobs(value: &str) -> Result<usize> {
    match value {
        "1" => Ok(1),
        "2" => Ok(2),
        _ => Err("SCRINIUM_E2E_JOBS must be 1 or 2".into()),
    }
}

/// Require each ordered, independent observation exactly once.
pub fn verify(expected: &[&str], completed: &[&str], success: bool) -> Result {
    if !success
        || expected.is_empty()
        || expected != completed
        || expected
            .iter()
            .enumerate()
            .any(|(i, id)| expected[..i].contains(id))
    {
        return Err(format!(
            "exit success={success}, expected {expected:?}, observed {completed:?}"
        )
        .into());
    }
    Ok(())
}

fn run_one(binary: &Path, dir: &Path, suite: &str) -> Result {
    let start = Instant::now();
    let path = dir.join(suite);
    fs::create_dir(&path)?;
    let log = dir.join(format!("{suite}.log"));
    let file = File::create(&log)?;
    let mut task = Owned::spawn(
        Command::new(env::current_exe()?)
            .arg("worker")
            .env("SCRINIUM_QA_SUPERVISOR", std::process::id().to_string())
            .arg(suite)
            .arg(binary)
            .arg(&path)
            .stdout(file.try_clone()?)
            .stderr(file),
    )?;
    let status = task.wait(Duration::from_secs(2400))?;
    let text = fs::read_to_string(log)?;
    println!("{text}");
    println!(
        "E2E suite={suite} exit={status} seconds={:.2}",
        start.elapsed().as_secs_f64()
    );
    let ledger: toml::Table = toml::from_str(include_str!("../../../tests/qa/scenarios.toml"))?;
    let expected: Vec<_> = ledger["scenario"]
        .as_array()
        .ok_or("missing scenarios")?
        .iter()
        .filter(|row| row["suite"].as_str() == Some(suite))
        .filter_map(|row| row["id"].as_str())
        .collect();
    let actual: Vec<_> = text
        .lines()
        .filter_map(|line| line.strip_prefix("PASS "))
        .collect();
    verify(&expected, &actual, status.success())
}

/// Spawn both workers even when the first suite fails.
pub fn run(binary: &Path, reports: &Path, limit: usize) -> Result {
    let start = Instant::now();
    fs::create_dir_all(reports)?;
    let root = tempfile::Builder::new()
        .prefix(&format!("jobs-{limit}-"))
        .tempdir_in(reports)?
        .keep();
    println!("E2E reports: {}", root.display());
    let mut failed = 0;
    for batch in SUITES.chunks(jobs(&limit.to_string())?) {
        std::thread::scope(|scope| {
            let handles: Vec<_> = batch
                .iter()
                .map(|suite| {
                    scope.spawn(|| run_one(binary, &root, suite).map_err(|e| e.to_string()))
                })
                .collect();
            for job in handles {
                match job.join() {
                    Ok(Ok(())) => (),
                    Ok(Err(e)) => {
                        failed += 1;
                        eprintln!("{e}")
                    }
                    Err(_) => {
                        failed += 1;
                        eprintln!("suite worker stopped unexpectedly")
                    }
                }
            }
        });
    }
    println!(
        "E2E jobs={limit} failed={failed} seconds={:.2}",
        start.elapsed().as_secs_f64()
    );
    if failed > 0 {
        return Err("desktop suite failed".into());
    }
    Ok(())
}
