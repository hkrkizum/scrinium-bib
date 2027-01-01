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
        [cmd, engine, case, binary, reports] if cmd == "compare" => {
            scrinium_e2e::parity::compare(engine, case, binary, Path::new(reports))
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
        _ => Err("expected pilot BINARY REPORTS".into()),
    }
}
