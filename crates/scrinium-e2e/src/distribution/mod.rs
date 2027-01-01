//! Tests of the extracted release. No helper belongs inside the package.
mod credits;
mod linux;
#[cfg(test)]
mod tests;
#[cfg(any(windows, test))]
mod windows;
mod workers;

use crate::{
    documents::manuscripts::{check_odt_worker, worker},
    environment::{Profile, Result},
};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn source() -> Result<PathBuf> {
    for root in [
        std::env::current_dir()?,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
    ] {
        if root
            .join("crates/reference-citation/assets/NOTICE.txt")
            .is_file()
        {
            return Ok(root);
        }
    }
    Err("Run the QA helper from the source checkout".into())
}

fn markers_ok(data: &[u8]) -> Result {
    let required = [
        "word-standard\t",
        "project-word-start\t",
        "preview-body\t",
        "preview-pages\t",
        "draft-standard\t",
    ];
    let banned = [
        "ScriniumEditButton",
        "--word-docx-check",
        "--word-pick",
        "word-setup-title\t",
        "scrinium_word.dll",
        "SCRINIUM_WRITER_LIBRARY",
    ];
    for (names, expected) in [(&required[..], true), (&banned[..], false)] {
        for marker in names {
            if memchr::memmem::find(data, marker.as_bytes()).is_some() != expected {
                return Err(format!("Expected {marker:?} present={expected}").into());
            }
        }
    }
    Ok(())
}

fn styles(gui: &Path, profile: &Profile) -> Result {
    let output = worker(profile, gui, &["--check-citation-styles"], &[], 20, true)?;
    // GUI subsystem applications without a console can return an empty response on Windows.
    if !cfg!(windows) && output.trim_ascii() != b"Citation style checks passed: 6" {
        return Err("Expected checks of all six citation styles".into());
    }
    Ok(())
}

fn bundle(root: &Path) -> Result {
    let name = if cfg!(windows) {
        "scrinium-bib.exe"
    } else {
        "scrinium-bib"
    };
    let mut entries = fs::read_dir(root)?;
    let first = entries.next().ok_or("Empty package")??;
    if first.file_name() != name || !first.file_type()?.is_file() || entries.next().is_some() {
        return Err(format!("Expected {name} and no sidecars").into());
    }
    let gui = first.path().canonicalize()?;
    markers_ok(&fs::read(&gui)?)?;
    check_executable(&gui)
}

fn check_executable(gui: &Path) -> Result {
    let profile = Profile::new()?;
    let source = source()?;
    credits::attribution(&source.join("crates/reference-citation/assets"))?;
    credits::installed(
        &source,
        &worker(&profile, gui, &["--licenses-json"], &[], 20, true)?,
    )?;
    styles(gui, &profile)?;
    workers::check(&profile, gui)?;
    check_odt_worker(gui)
}

/// Verify one package or the input assets before distribution.
pub fn run(args: &[String]) -> Result {
    match args {
        [cmd, path] if cmd == "attribution" => credits::attribution(Path::new(path)),
        [cmd, path] if cmd == "workers" => check_executable(&Path::new(path).canonicalize()?),
        #[cfg(windows)]
        [cmd, path] if cmd == "windows" => windows::startup(Path::new(path)),
        #[cfg(windows)]
        [cmd, exe, folder] if cmd == "installer" => {
            windows::exercise(Path::new(exe), Path::new(folder))
        }
        [cmd, path] if cmd == "bundle" => bundle(Path::new(path)),
        [cmd, path] if cmd == "linux" => linux::run(&Path::new(path).canonicalize()?),
        _ => Err("Unknown distribution check or incorrect number of arguments".into()),
    }
}
