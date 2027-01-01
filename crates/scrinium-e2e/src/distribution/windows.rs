//! Windows-specific release probes, with cross-platform result checks.
use super::{Path, Result};
use serde_json::{Value, json};

#[cfg(windows)]
#[path = "installer.rs"]
mod installer;
#[cfg(windows)]
#[path = "windows_ui.rs"]
mod ui;
#[cfg(windows)]
pub(super) use self::installer::exercise;
#[cfg(windows)]
pub(super) use self::ui::startup;

fn selected(pid: u32, title: &str, visible: bool, expected: u32, name: &str) -> bool {
    visible && pid == expected && title.starts_with("Scrinium Bib - ") && title.ends_with(name)
}

fn report(phase: &str, data: &Value, expected: usize) -> Result<Value> {
    let entries = data
        .as_array()
        .ok_or("Missing Windows memory observations")?;
    if entries.len() != expected || entries.is_empty() {
        return Err(format!("Incomplete {phase} observations").into());
    }
    let mut resident = vec![];
    let mut peak = 0;
    for row in entries {
        let [ws, commit] = row.as_array().ok_or("Missing memory sample")?.as_slice() else {
            return Err("Incomplete observation".into());
        };
        resident.push(ws.as_u64().ok_or("Missing working set")?);
        peak = peak.max(commit.as_u64().ok_or("Missing private commit")?);
    }
    resident.sort_unstable();
    let median = (resident[(expected - 1) / 2] as f64 + resident[expected / 2] as f64) / 2.;
    let mib = |bytes: f64| (bytes * 10. / 1048576.).round_ties_even() / 10.;
    Ok(
        json!({"phase":phase,"samples":expected,"median_working_set_mib":mib(median),"peak_sampled_commit_mib":mib(peak as f64)}),
    )
}

fn hosted(win: bool, actions: &str, runner: &str, arch: &str) -> bool {
    win && actions == "true" && runner == "github-hosted" && arch == "X64"
}

fn validate_script(script: &str, license: &str) -> Result {
    if !license.starts_with("MIT License") {
        return Err("Expected project MIT license".into());
    }
    let mut commands = script.lines().filter(|s| s.starts_with('!')).map(str::trim);
    for step in [
        "!insertmacro MUI_PAGE_WELCOME",
        "!define MUI_LICENSEPAGE_CHECKBOX",
        "!insertmacro MUI_PAGE_LICENSE \"LICENSE\"",
        "!insertmacro MUI_PAGE_DIRECTORY",
        "!insertmacro MUI_PAGE_INSTFILES",
    ] {
        if !commands.any(|s| s == step) {
            return Err(format!("Missing or misordered NSIS page: {step}").into());
        }
    }
    Ok(())
}

fn verify_registration(info: &Value, folder: &Path, version: &str) -> Result {
    let base = version.split('-').next().ok_or("Invalid package version")?;
    let app = folder.join("scrinium-bib.exe");
    let uninstall = folder.join("uninstall.exe");
    let fields = [
        ("DisplayName", "Scrinium Bib".to_owned()),
        ("DisplayVersion", version.to_owned()),
        ("NumericVersion", format!("{base}.0")),
        ("InstallLocation", folder.display().to_string()),
        ("DisplayIcon", app.display().to_string()),
        ("UninstallString", format!("\"{}\"", uninstall.display())),
        (
            "QuietUninstallString",
            format!("\"{}\" /S", uninstall.display()),
        ),
    ];
    for (key, value) in fields {
        if info[key] != value {
            return Err(format!("Wrong uninstall registry field {key}").into());
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "windows_tests.rs"]
mod tests;
