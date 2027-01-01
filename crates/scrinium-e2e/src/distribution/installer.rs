//! Guard every installer action with the same disposable runner and fresh-path checks.
use super::{Path, Result, Value, hosted, ui::powershell, validate_script, verify_registration};
use crate::{
    distribution::{source, styles},
    environment::{Owned, Profile, until},
};
use std::{
    env,
    fs::{self, File},
    io::{ErrorKind, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
    time::Duration,
};

const NAME: &str = "Scrinium Bib";
const EXE: &str = "scrinium-bib.exe";
const ORIGINAL: &[u8] = b"Unrelated user data";

const REGISTRY: &str = r#"
$keyName = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\Scrinium Bib'
foreach ($view in @('Registry64','Registry32')) {
    $user = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser',$view)
    $key = $user.OpenSubKey($keyName,$false)
    if ($null -ne $key) {
        $result = @{}
        foreach ($name in $key.GetValueNames()) { $result[$name]=$key.GetValue($name) }
        $result | ConvertTo-Json -Compress
        exit 0
    }
}
'null'
"#;

// UI Automation addresses only controls on this PID. Never click Install.
const PAGES: &str = r#"
function Control($window,[string]$id) {
    $match = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::AutomationIdProperty,$id)
    foreach ($control in $window.FindAll([Windows.Automation.TreeScope]::Descendants,$match)) {
        if ($control.Current.ProcessId -eq $process.Id -and !$control.Current.IsOffscreen) { return $control }
    }
}
function Advance($button) {
    Owned $button
    $label = $button.Current.Name.Replace('&','')
    $ja = [string][char]0x6b21 + [char]0x3078
    if (!$button.Current.IsEnabled -or !($label.StartsWith('Next') -or $label.StartsWith($ja))) { throw 'Unexpected welcome or license button' }
    $button.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
}
$dialog = Wait-For {
    $w = Main-Window
    if ($w -and $w.Current.Name.Contains('Scrinium Bib')) {
        $nextButton = Control $w '1'
        $back = Control $w '3'
        if ($nextButton -and $nextButton.Current.IsEnabled -and (!$back -or !$back.Current.IsEnabled)) { $w }
    }
} 60
$advance = Control $dialog '1'
Advance $advance
$agreement = Wait-For { Control $dialog '1034' } 60
$license = Wait-For { Control $dialog '1000' } 60
Owned $license
$display = $license.GetCurrentPattern([Windows.Automation.TextPattern]::Pattern).DocumentRange.GetText(-1)
$expected = [IO.File]::ReadAllText((Resolve-Path -LiteralPath 'LICENSE').Path)
if (($display.Trim() -replace '\s+',' ') -cne ($expected.Trim() -replace '\s+',' ')) { throw 'Incorrect MIT license' }
Owned $agreement
$toggle = $agreement.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern)
if ($toggle.Current.ToggleState -ne 'Off' -or $advance.Current.IsEnabled) { throw 'Expected unchecked mandatory agreement' }
$toggle.Toggle()
$accepted = Wait-For { $toggle.Current.ToggleState -eq 'On' -and $advance.Current.IsEnabled } 60
Advance $advance
$edit = Wait-For { Control $dialog '1019' } 60
Owned $edit
$directory = $edit.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).Current.Value
@{ directory = $directory; text = $display } | ConvertTo-Json -Compress
"#;

fn registry() -> Result<Value> {
    powershell(REGISTRY, None, 15)
}

fn present(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn fresh(paths: &[&Path]) -> Result {
    for path in paths {
        if present(path)? {
            return Err(format!("Refusing to change existing path {}", path.display()).into());
        }
    }
    if !registry()?.is_null() {
        return Err("Refusing to replace an existing registration".into());
    }
    Ok(())
}

fn wizard(setup: &Path, default: &Path, license: &str) -> Result {
    let temp = Profile::new()?;
    let mut process = Owned::spawn(
        Command::new(setup)
            .env("TEMP", temp.root())
            .env("TMP", temp.root()),
    )?;
    let result = powershell(PAGES, Some(process.pid()), 70)?;
    process.alive()?;
    process.interrupt()?;
    process.wait(Duration::from_secs(10))?;
    if result["directory"].as_str().map(Path::new) != Some(default)
        || !result["text"]
            .as_str()
            .ok_or("Missing displayed license")?
            .split_whitespace()
            .eq(license.split_whitespace())
    {
        return Err("Unexpected default directory or MIT license".into());
    }
    Ok(())
}

fn run(setup: &Path, folder: Option<&Path>, reject: bool) -> Result {
    let mut cmd = Command::new(setup);
    cmd.arg("/S");
    if let Some(directory) = folder {
        // NSIS consumes the remainder of the command line including spaces.
        cmd.raw_arg(format!("/D={}", directory.display()));
    }
    let status = Owned::spawn(&mut cmd)?.wait(Duration::from_secs(120))?;
    if status.code().is_none() || status.success() == reject {
        return Err(format!("Unexpected setup exit {status}, expected rejection={reject}").into());
    }
    Ok(())
}

fn sentinel(path: &Path) -> Result {
    File::create_new(path)?.write_all(ORIGINAL)?;
    Ok(())
}

fn preserved(path: &Path) -> Result {
    if fs::read(path)? != ORIGINAL {
        return Err(format!("Unexpected change to {}", path.display()).into());
    }
    Ok(())
}

fn remove(
    folder: &Path,
    shortcut: &Path,
    protected: &[PathBuf],
    settings: &[PathBuf],
    purge: bool,
) -> Result {
    let uninstall = folder.join("uninstall.exe");
    let mut cmd = Command::new(&uninstall);
    cmd.arg("/S");
    let mut pending = vec![folder.join(EXE), uninstall, shortcut.to_path_buf()];
    if purge {
        cmd.arg("/SETTINGS=remove");
        pending.extend_from_slice(settings);
    }
    Owned::spawn(&mut cmd)?.close(Duration::from_secs(60))?;
    // NSIS can return while a temporary copy is still removing the files.
    until("uninstall", Duration::from_secs(60), || {
        for path in &pending {
            if present(path)? {
                return Ok(false);
            }
        }
        Ok(registry()?.is_null())
    })?;
    for path in protected {
        preserved(path)?
    }
    if !purge {
        for path in settings {
            preserved(path)?
        }
    }
    Ok(())
}

fn variable(key: &str) -> Result<String> {
    Ok(env::var(key)?)
}

pub(in crate::distribution) fn exercise(setup: &Path, package: &Path) -> Result {
    if !hosted(
        cfg!(all(windows, target_arch = "x86_64")),
        &variable("GITHUB_ACTIONS")?,
        &variable("RUNNER_ENVIRONMENT")?,
        &variable("RUNNER_ARCH")?,
    ) {
        return Err("Expected disposable GitHub-hosted Windows x64 runner".into());
    }
    let root = source()?;
    let license = fs::read_to_string(root.join("LICENSE"))?;
    validate_script(
        &fs::read_to_string(root.join("scripts/release/windows-installer.nsi"))?,
        &license,
    )?;
    let manifest: toml::Value =
        toml::from_str(&fs::read_to_string(root.join("dist-workspace.toml"))?)?;
    let version = manifest
        .get("package")
        .and_then(|v| v.get("version"))
        .and_then(toml::Value::as_str)
        .ok_or("Missing version")?;
    let setup = setup.canonicalize()?;
    let source = package.join(EXE).canonicalize()?;
    let default = PathBuf::from(variable("LOCALAPPDATA")?)
        .join("Programs")
        .join(NAME);
    let home = PathBuf::from(variable("APPDATA")?);
    let preferences = home.join("Scrinium");
    let shortcut = home.join(r"Microsoft\Windows\Start Menu\Programs\Scrinium Bib.lnk");
    let verify = |folder: &Path| -> Result {
        if fs::read(&source)? != fs::read(folder.join(EXE))?
            || !shortcut.is_file()
            || shortcut.metadata()?.len() == 0
            || !folder.join("uninstall.exe").is_file()
        {
            return Err("Installation differs from the tested ZIP or lacks required files".into());
        }
        verify_registration(&registry()?, folder, version)
    };
    let paths = [default.as_path(), preferences.as_path(), shortcut.as_path()];
    fresh(&paths)?;
    wizard(&setup, &default, &license)?;
    fresh(&paths)?;
    fs::create_dir(&preferences)?;
    let optional = ["config.toml", "state.toml", "shortcuts.toml"].map(|s| preferences.join(s));
    let mut protected = [
        "config.toml.before-theme",
        "library.toml",
        "library.sqlite3",
        "paper.pdf",
        "personal.csl",
        "backup.zip",
        "project.qmd",
    ]
    .map(|s| preferences.join(s))
    .to_vec();
    for path in optional.iter().chain(&protected) {
        sentinel(path)?
    }
    fs::create_dir_all(&default)?;
    let portable = default.join(EXE);
    sentinel(&portable)?;
    run(&setup, None, true)?;
    preserved(&portable)?;
    fresh(&[&shortcut])?;
    fs::remove_file(&portable)?;
    run(&setup, None, false)?;
    verify(&default)?;
    styles(&portable, &Profile::new()?)?;
    let paper = default.join("library.sqlite3");
    sentinel(&paper)?;
    protected.push(paper);
    remove(&default, &shortcut, &protected, &optional, false)?;

    let temp = Profile::new()?;
    let custom = temp
        .root()
        .join("My Apps")
        .join("\u{6587}\u{732e} Scrinium");
    fs::create_dir_all(&custom)?;
    let foreign = custom.join("uninstall.exe");
    sentinel(&foreign)?;
    run(&setup, Some(&custom), true)?;
    preserved(&foreign)?;
    fresh(&[&custom.join(EXE), &shortcut])?;
    fs::remove_file(foreign)?;
    run(&setup, Some(&custom), false)?;
    verify(&custom)?;
    let other = custom.join("paper.pdf");
    sentinel(&other)?;
    protected.push(other.clone());
    run(&setup, Some(&default), true)?;
    verify(&custom)?;
    run(&setup, None, false)?;
    verify(&custom)?;
    if present(&portable)? {
        return Err("Duplicate installation".into());
    }
    preserved(&other)?;
    remove(&custom, &shortcut, &protected, &optional, true)
}
