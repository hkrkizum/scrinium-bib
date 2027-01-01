//! Local entry point. Network requests and publication belong to Nushell.
use scrinium_qa::{Result, baseline, performance, plan};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [action, suite, selection] if action == "plan" => {
            println!(
                "{}",
                serde_json::to_string(&plan::cases(suite, selection)?)?
            );
            Ok(())
        }
        [action, suite, selection, workspace, desktop] if action == "measure" => {
            performance::measure(suite, selection, workspace.into(), desktop.into())
        }
        [action] if action == "report" => performance::publish(),
        [action, directory, mode, cpu, runs @ ..] if action == "collect" => {
            let progress = match mode.as_str() {
                "progress" => true,
                "candidate" => false,
                _ => return Err("expected progress or candidate".into()),
            };
            let selected = (!cpu.is_empty()).then_some(cpu.as_str());
            let report = baseline::from_logs(directory.as_ref(), runs, progress, selected)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(())
        }
        _ => Err("expected collect, plan, measure or report".into()),
    }
}
