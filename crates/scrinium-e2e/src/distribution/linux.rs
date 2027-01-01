//! Exercise the chooser under xvfb-run in a minimal Ubuntu container.
use super::{Path, Profile, Result};
use crate::environment::{Owned, until};
use std::{
    env,
    io::{Read, Seek},
    process::Command,
    time::Duration,
};

pub(super) fn dependencies(linked: &str, installed: &str) -> Result {
    if ["libxkbcommon", "libxcb-xkb", "not found"]
        .iter()
        .any(|m| linked.contains(m))
        || installed.contains("libxkbcommon-x11.so.0")
    {
        return Err("Unexpected installed or linked startup dependency".into());
    }
    Ok(())
}

fn capture(cmd: &mut Command, seconds: u64, missing: bool) -> Result<String> {
    let mut out = tempfile::tempfile()?;
    let status = Owned::spawn(cmd.stdout(out.try_clone()?))?.wait(Duration::from_secs(seconds))?;
    if !status.success() && !(missing && status.code() == Some(1)) {
        return Err(format!(
            "{} failed with {status}",
            cmd.get_program().to_string_lossy()
        )
        .into());
    }
    out.rewind()?;
    let mut text = String::new();
    out.take(2 * 1024 * 1024).read_to_string(&mut text)?;
    Ok(text)
}

pub(super) fn run(binary: &Path) -> Result {
    if !cfg!(target_os = "linux") {
        return Err("Expected the Linux runtime image".into());
    }
    let linked = capture(Command::new("ldd").arg(binary), 10, false)?;
    println!("{linked}");
    dependencies(
        &linked,
        &capture(Command::new("ldconfig").arg("-p"), 10, false)?,
    )?;
    let display = env::var("DISPLAY")?;
    let auth = env::var("XAUTHORITY")?;
    let icd = env::var("VK_ICD_FILENAMES")?;
    if !Path::new(&auth).is_file()
        || !auth.contains("xvfb-run.")
        || !Path::new(&icd).is_file()
        || display
            .strip_prefix(':')
            .and_then(|s| s.parse::<u32>().ok())
            .is_none()
    {
        return Err("Expected a private xvfb-run display and software Vulkan driver".into());
    }
    let profile = Profile::new()?;
    let tool = || {
        let mut command = profile.command("xdotool");
        command.env("DISPLAY", &display).env("XAUTHORITY", &auth);
        command
    };
    let mut app = Owned::spawn(
        profile
            .command(binary)
            .env_remove("LD_LIBRARY_PATH")
            .env_remove("VK_DRIVER_FILES")
            .env_remove("FONTCONFIG_FILE")
            .env_remove("SCRINIUM_CONFIG_DIR")
            .env("DISPLAY", &display)
            .env("XAUTHORITY", &auth)
            .env("VK_ICD_FILENAMES", icd)
            .env("LIBGL_ALWAYS_SOFTWARE", "1"),
    )?;
    let mut chooser = None;
    until("library chooser", Duration::from_secs(45), || {
        app.alive()?;
        let windows = capture(
            tool().args(["search", "--onlyvisible", "--pid", &app.pid().to_string()]),
            5,
            true,
        )?;
        for window in windows.split_whitespace() {
            let title = capture(tool().args(["getwindowname", window]), 5, false)?;
            if title.trim() == "\u{30e9}\u{30a4}\u{30d6}\u{30e9}\u{30ea}\u{3092}\u{9078}\u{629e}" {
                chooser = Some(window.to_owned());
                return Ok(true);
            }
        }
        Ok(false)
    })?;
    let window = chooser.ok_or("Missing library chooser")?;
    app.alive()?;
    capture(
        tool().args(["windowfocus", "--sync", &window, "key", "Escape"]),
        5,
        false,
    )?;
    app.close(Duration::from_secs(15))
}
