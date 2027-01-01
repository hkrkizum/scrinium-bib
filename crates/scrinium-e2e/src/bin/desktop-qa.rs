//! An explicit binary, never a test harness in workspace runs.
use scrinium_e2e::{
    driver::{Desktop, lease},
    environment::Result,
    scenarios,
};
use std::{env, path::Path};
fn main() -> Result {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, rest @ ..] if cmd == "distribution" => scrinium_e2e::distribution::run(rest),
        [cmd, engine, case, binary, reports] if cmd == "compare" => {
            scrinium_e2e::parity::compare(engine, case, binary, Path::new(reports))
        }
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        [cmd, task, rest @ ..] if cmd == "perf" => {
            scrinium_e2e::environment::worker(|| match task.as_str() {
                "desktop" => scrinium_e2e::perf::desktop::run(rest),
                "library-screen" => scrinium_e2e::perf::library_screen::run(rest),
                "word-many" => {
                    let [binary] = rest else {
                        return Err("word-many BINARY".into());
                    };
                    let dir = Path::new("target/e2e/word-many");
                    let d = Desktop::new(Path::new(binary), dir)?;
                    d.scenario("word-many");
                    let result = scrinium_e2e::perf::word_many::measure(&d);
                    let clean = d.finish();
                    let row = result?;
                    clean?;
                    println!("{row}");
                    Ok(())
                }
                "word-preview" => scrinium_e2e::perf::word_preview::run(rest),
                _ => Err("unknown measurement".into()),
            })
        }
        [cmd] if cmd == "lease" => lease(),
        [cmd, binary, reports] if cmd == "run" => {
            let jobs = scrinium_e2e::runner::jobs(
                &env::var("SCRINIUM_E2E_JOBS").unwrap_or_else(|_| "2".to_string()),
            )?;
            scrinium_e2e::runner::run(Path::new(binary), Path::new(reports), jobs)
        }
        [cmd, suite, binary, reports] if cmd == "worker" => {
            scrinium_e2e::environment::worker(|| {
                let d = Desktop::new(Path::new(binary), Path::new(reports))?;
                let result = scenarios::suite(&d, suite);
                result.and(d.finish())
            })
        }
        [case, binary, reports]
            if matches!(
                case.as_str(),
                "pilot" | "pilot-timeout" | "pilot-wrong" | "pilot-exit"
            ) =>
        {
            scrinium_e2e::environment::worker(|| {
                let d = Desktop::new(Path::new(binary), Path::new(reports))?;
                let result = scenarios::pilot(&d, case);
                result.and(d.finish())
            })
        }
        _ => scrinium_e2e::documents::run(&args),
    }
}
