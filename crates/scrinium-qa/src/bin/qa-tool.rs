//! Local entry point. Network requests and publication belong to Nushell.
use scrinium_qa::{Result, architecture, baseline, images, performance, plan};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [action] if action == "coverage" => {
            let data = std::io::read_to_string(std::io::stdin())?;
            let files = scrinium_qa::line_coverage::read(&std::env::current_dir()?, &data)?;
            println!("{}", serde_json::to_string(&files)?);
            Ok(())
        }
        [action] if action == "product-dependencies" => scrinium_qa::product::check(),
        [action, paths @ ..] if action == "images" => images::check(paths),
        [action] if action == "architecture" => {
            architecture::check(&std::io::read_to_string(std::io::stdin())?)
        }
        [action, ids @ ..] if action == "bylaw" => {
            architecture::verify(&serde_json::from_reader(std::io::stdin())?, ids)
        }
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
        _ => Err("expected architecture, bylaw, collect, coverage, images, plan, measure, product-dependencies or report".into()),
    }
}
