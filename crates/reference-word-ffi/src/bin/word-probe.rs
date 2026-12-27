//! Explicit, read-only Automation probe. Nothing runs on ordinary app startup.
#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--inspect" => inspect(false),
        [flag, name] if flag == "--inspect" && name == "--show-name" => inspect(true),
        _ => {
            eprintln!("Usage: word-probe --inspect [--show-name]");
            if args.len() == 1 && args[0] == "--help" {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
    }
}

#[cfg(windows)]
fn inspect(show_name: bool) -> ExitCode {
    use scrinium_word::{InspectionError, inspect_running_word};
    match inspect_running_word(show_name) {
        Ok(report) => {
            print!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("inspection_failed={error:?}");
            match error {
                InspectionError::WordUnavailable => ExitCode::from(3),
                InspectionError::NoDocument => ExitCode::from(4),
                InspectionError::Busy => ExitCode::from(5),
                _ => ExitCode::FAILURE,
            }
        }
    }
}

#[cfg(not(windows))]
fn inspect(_: bool) -> ExitCode {
    eprintln!("Word Automation requires Windows.");
    ExitCode::FAILURE
}
