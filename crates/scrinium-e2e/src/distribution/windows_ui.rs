//! Use built-in Windows automation for actions on the exact owned process.
use super::{Path, Result, Value, report, selected};
use crate::{
    environment::{Owned, Profile},
    fixtures::read_db,
};
use std::{
    env,
    fs::{self, OpenOptions},
    io::{Read, Seek, Write},
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};

pub(super) fn powershell(body: &str, pid: Option<u32>, timeout: u64) -> Result<Value> {
    let root = PathBuf::from(env::var_os("SystemRoot").ok_or("Missing Windows root")?);
    let mut command = Command::new(root.join("System32/WindowsPowerShell/v1.0/powershell.exe"));
    let mut output = tempfile::tempfile()?;
    // Only constant commands are sent to PowerShell. No paths or user data are interpolated.
    let mut script = String::from(
        "$ErrorActionPreference='Stop'\n[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)\n",
    );
    if let Some(pid) = pid {
        command.env("SCRINIUM_OWNED_PID", pid.to_string());
        script.push_str(FIND_WINDOW);
    }
    script.push_str(body);
    command
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &script,
        ])
        .stdin(Stdio::null())
        .stdout(output.try_clone()?);
    Owned::spawn(&mut command)?.close(Duration::from_secs(timeout))?;
    output.rewind()?;
    let mut bytes = vec![];
    output.take(1024 * 1024).read_to_end(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

const FIND_WINDOW: &str = r#"
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$process = Get-Process -Id ([int]$env:SCRINIUM_OWNED_PID)
$watch = [Diagnostics.Stopwatch]::StartNew()
function Wait-For([scriptblock]$probe, [int]$limit) {
    while ($watch.Elapsed.TotalSeconds -lt $limit) {
        if ($process.HasExited) { throw 'Process exited before window verification' }
        $result = & $probe
        if ($result) { return $result }
        Start-Sleep -Milliseconds 100
    }
    throw 'Timed out waiting for the private window'
}
function Owned($element) {
    if (!$element -or $process.HasExited -or $element.Current.ProcessId -ne $process.Id -or $element.Current.IsOffscreen) {
        throw 'Lost the private window'
    }
}
function Main-Window {
    $process.Refresh()
    if ($process.MainWindowHandle -eq [IntPtr]::Zero) { return }
    $window = [Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
    if ($window.Current.ProcessId -eq $process.Id -and !$window.Current.IsOffscreen) { return $window }
}
"#;

const MEASURE: &str = r#"
$window = Wait-For {
    $w = Main-Window
    if ($w -and $w.Current.Name.StartsWith('Scrinium Bib - ') -and $w.Current.Name.EndsWith('test.sqlite3')) { $w }
} 45
Owned $window
$transform = $window.GetCurrentPattern([Windows.Automation.TransformPattern]::Pattern)
$report = @{ process = $window.Current.ProcessId; title = $window.Current.Name; visible = !$window.Current.IsOffscreen }
foreach ($phase in @('startup','resize','idle')) {
    $widths = switch ($phase) {
        'startup' { @(1100) * 5 }
        'resize' { @(980,1150) * 8 }
        'idle' { @(0) * 10 }
    }
    $samples = @()
    foreach ($width in $widths) {
        Owned $window
        if ($width) {
            $transform.Move(0,0)
            $transform.Resize($width,720)
        }
        Start-Sleep -Milliseconds 250
        $process.Refresh()
        if ($process.HasExited) { throw 'Unexpected process exit' }
        $samples += ,@($process.WorkingSet64,$process.PrivateMemorySize64)
    }
    $report[$phase] = $samples
}
Owned $window
if (!$process.CloseMainWindow()) { throw 'Could not close the library window' }
$report | ConvertTo-Json -Compress -Depth 6
"#;

pub(in crate::distribution) fn startup(path: &Path) -> Result {
    let binary = fs::canonicalize(path)?;
    let profile = Profile::new()?;
    let root = profile.root();
    let db = root.join("test.sqlite3");
    for reopen in [false, true] {
        let mut cmd = Command::new(&binary);
        cmd.current_dir(root)
            .env("SCRINIUM_CONFIG_DIR", root.join("config"))
            .stdin(Stdio::null());
        if reopen {
            cmd.arg("--open-existing");
        }
        let mut app = Owned::spawn(cmd.arg(&db))?;
        let observations = powershell(MEASURE, Some(app.pid()), 65)?;
        app.close(Duration::from_secs(20))?;
        if !selected(
            observations["process"]
                .as_u64()
                .ok_or("Missing window owner")?
                .try_into()?,
            observations["title"].as_str().ok_or("Missing title")?,
            observations["visible"] == true,
            app.pid(),
            "test.sqlite3",
        ) {
            return Err("Window did not belong to the isolated test database".into());
        }
        for (phase, count) in [("startup", 5), ("resize", 16), ("idle", 10)] {
            let summary = report(phase, &observations[phase], count)?;
            println!("{summary}");
            if let Some(path) = env::var_os("GITHUB_STEP_SUMMARY") {
                let mut file = OpenOptions::new().append(true).open(path)?;
                writeln!(
                    file,
                    "- Windows {phase} ({count} samples) median working set {} MiB, peak sampled private commit {} MiB",
                    summary["median_working_set_mib"], summary["peak_sampled_commit_mib"]
                )?;
            }
        }
        let conn = read_db(&db)?;
        let count: i64 = conn.query_row("SELECT count(*) FROM works", [], |row| row.get(0))?;
        let status: String = conn.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
        if count != 0 || status != "ok" {
            return Err("Unexpected SQLite contents or integrity error".into());
        }
    }
    Ok(())
}
