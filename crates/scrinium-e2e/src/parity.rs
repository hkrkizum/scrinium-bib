//! Temporary, Linux-only comparison. No results here count towards Full.
use crate::environment::{Owned, Result, worker};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

/// A broken launcher is not a successful negative test.
pub fn matches_case(case: &str, ok: bool, text: &str, screenshot: bool) -> bool {
    if case == "pilot" {
        return ok && text.lines().filter(|s| *s == "PASS library.pilot").count() == 1;
    }
    !ok && screenshot
        && !text.contains("PASS library.pilot")
        && match case {
            "pilot-wrong" => {
                text.contains("copied citation key") || text.contains("copy after restart")
            }
            "pilot-exit" => text.contains("unexpected exit"),
            "pilot-timeout" => text.contains("forced deadline"),
            _ => false,
        }
}

#[derive(Default)]
struct Samples {
    // Separate the driver itself from its helpers and the GUI under test.
    ticks: BTreeMap<u32, u64>,
    peak_kib: u64,
}
impl Samples {
    fn update(&mut self, id: u32, cpu: u64, status: &str) {
        self.ticks.insert(id, cpu);
        if let Some(rss) = status
            .lines()
            .find_map(|s| s.strip_prefix("VmHWM:"))
            .and_then(|s| s.split_whitespace().next())
            .and_then(|s| s.parse::<u64>().ok())
        {
            self.peak_kib = self.peak_kib.max(rss);
        }
    }
}
fn sample(pid: u32, driver: &mut Samples, app: &mut Samples) {
    let path = format!("/proc/{pid}");
    if let Ok(stat) = fs::read_to_string(format!("{path}/stat"))
        && let Some((name, rest)) = stat.split_once(") ")
        && let Some((_, exe)) = name.split_once('(')
    {
        let data: Vec<_> = rest.split_whitespace().collect();
        if let (Some(user), Some(sys)) = (
            data.get(11).and_then(|s| s.parse::<u64>().ok()),
            data.get(12).and_then(|s| s.parse::<u64>().ok()),
        ) && let Ok(status) = fs::read_to_string(format!("{path}/status"))
        {
            match exe {
                "desktop-qa" | "python3" | "python" | "python3.13" | "python3.14" => {
                    driver.update(pid, user + sys, &status)
                }
                "scrinium-bib" => app.update(pid, user + sys, &status),
                _ => (),
            }
        }
    }
}

/// Sample a matched trial using a monotonic clock. Retain all failures.
pub fn compare(engine: &str, case: &str, binary: &str, directory: &Path) -> Result {
    fs::create_dir(directory)?;
    let file = File::create(directory.join("driver.log"))?;
    let mut cmd = match engine {
        "python" => {
            let mut c = Command::new("python3");
            c.args([
                "-B",
                "tests/test_library_e2e.py",
                binary,
                "--pilot",
                case,
                "--reports",
            ]);
            c
        }
        "rust" => {
            let mut c = Command::new(env::current_exe()?);
            c.args([case, binary]);
            c
        }
        _ => return Err("unknown engine".into()),
    };
    cmd.arg(directory).stdout(file.try_clone()?).stderr(file);
    let mut app = Samples::default();
    let mut driver = Samples::default();
    let now = Instant::now();
    let mut finished = None;
    let result = worker(|| {
        let mut child = Owned::spawn(&mut cmd)?;
        loop {
            if now.elapsed() > Duration::from_secs(150) {
                return Err("trial timeout".into());
            }
            sample(child.pid(), &mut driver, &mut app);
            let log = if engine == "python" {
                directory.join(format!("{case}.log"))
            } else {
                directory.join("driver.log")
            };
            if let Ok(log) = fs::read_to_string(log) {
                for pid in log
                    .lines()
                    .filter_map(|line| {
                        line.strip_prefix("APP pid=")
                            .or_else(|| line.strip_prefix("DRIVER pid="))
                    })
                    .filter_map(|s| s.parse().ok())
                {
                    sample(pid, &mut driver, &mut app)
                }
            }
            if let Some(status) = child.poll()? {
                finished = Some(status);
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    });
    let elapsed = now.elapsed().as_millis();
    let text = fs::read_to_string(directory.join("driver.log"))?;
    let screenshot =
        directory.join(format!("{case}.png")).is_file() || directory.join("failure.png").is_file();
    let matched = finished
        .is_some_and(|status| matches_case(case, status.success(), &text, screenshot))
        && result.is_ok();
    println!(
        "{} {engine} {case} {matched} {elapsed} {} {} {} {} {} {}",
        directory.display(),
        driver.ticks.values().sum::<u64>(),
        driver.peak_kib,
        app.ticks.values().sum::<u64>(),
        app.peak_kib,
        app.ticks.len(),
        result.is_ok()
    );
    result?;
    if !matched {
        return Err(format!(
            "unexpected trial result {finished:?} in {}",
            directory.display()
        )
        .into());
    }
    Ok(())
}
