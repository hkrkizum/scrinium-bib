//! Local entry point. Network requests and publication belong to Nushell.
use scrinium_qa::{Result, baseline};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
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
        _ => Err("expected collect DIRECTORY MODE CPU RUN_ID ...".into()),
    }
}
