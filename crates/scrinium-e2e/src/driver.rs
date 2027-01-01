//! Input and observations confined to one disposable X server.
use crate::environment::{Owned, Profile, Result, until};
use std::{
    cell::RefCell,
    env,
    fs::{self, File},
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const TOOL: Duration = Duration::from_secs(5);
const WAIT: Duration = Duration::from_secs(25);

/// Called only by xvfb-run. Report the assigned display and keep its lease
/// until the parent closes stdin. This entry never drives an existing display.
pub fn lease() -> Result {
    let root = PathBuf::from(env::var_os("HOME").ok_or("missing temporary home")?);
    let file = root.join("xvfb.tmp");
    let mut handshake = File::create_new(&file)?;
    writeln!(handshake, "{}", env::var("DISPLAY")?)?;
    writeln!(handshake, "{}", env::var("XAUTHORITY")?)?;
    drop(handshake);
    fs::rename(&file, root.join("xvfb.ready"))?;
    std::io::copy(&mut std::io::stdin(), &mut std::io::sink())?;
    Ok(())
}

/// Each suite owns an X server and a profile. No user-supplied display is used.
pub struct Desktop {
    /// Executable under test, resolved before changing directory.
    pub binary: PathBuf,
    /// Database shared by successive application launches in this suite.
    pub db: PathBuf,
    /// Global settings in this private profile.
    pub config: PathBuf,
    app: RefCell<Option<Owned>>,
    clip: RefCell<Option<Owned>>,
    manager: Option<Owned>,
    server: Owned,
    profile: Profile,
    display: String,
    auth: String,
    reports: PathBuf,
    startup: Duration,
    id: RefCell<String>,
}

impl Desktop {
    /// Start a dedicated display. A foreground clipboard owner never escapes the suite.
    pub fn new(binary: &Path, reports: &Path) -> Result<Self> {
        Self::private(binary, reports, WAIT, false)
    }
    /// A private XWD framebuffer for timing visible changes without launching an image tool.
    pub fn measured(binary: &Path, reports: &Path, timeout: Duration) -> Result<Self> {
        Self::private(binary, reports, timeout, true)
    }
    fn private(
        binary: &Path,
        reports: &Path,
        startup: Duration,
        framebuffer: bool,
    ) -> Result<Self> {
        let binary = binary.canonicalize()?;
        if !binary.is_file() {
            return Err("expected a file for the test binary".into());
        }
        fs::create_dir_all(reports)?;
        let reports = reports.canonicalize()?;
        let profile = Profile::new()?;
        let home = profile.root();
        let mut screen = "-screen 0 1602x911x24 -nolisten tcp -noreset -r".to_owned();
        if framebuffer {
            screen.push_str(" -fbdir .");
        }
        let mut server = Owned::spawn(
            profile
                .command("xvfb-run")
                .args(["--auto-display", "--wait=0", "-s", &screen])
                .arg(env::current_exe()?)
                .arg("lease")
                .stdin(Stdio::piped()),
        )?;
        let ready = home.join("xvfb.ready");
        until("private X server", TOOL, || {
            server.alive()?;
            Ok(ready.is_file())
        })?;
        let text = fs::read_to_string(ready)?;
        let mut lines = text.lines();
        let display = lines.next().ok_or("missing display")?.to_owned();
        let auth = lines.next().ok_or("missing X authority")?.to_owned();
        if display
            .strip_prefix(':')
            .and_then(|n| n.parse::<u32>().ok())
            .is_none()
            || !Path::new(&auth).is_file()
        {
            return Err("invalid private X session".into());
        }
        let mut d = Self {
            binary,
            db: home.join("library.sqlite3"),
            config: home.join("scrinium/config.toml"),
            profile,
            server,
            display,
            auth,
            manager: None,
            app: RefCell::new(None),
            clip: RefCell::new(None),
            reports,
            startup,
            id: RefCell::new("setup".into()),
        };
        if d.has_wm()? {
            return Err("existing window manager on disposable display".into());
        }
        let mut manager = Owned::spawn(&mut d.command("dwm"))?;
        d.wait("window manager", || {
            manager.alive()?;
            d.has_wm()
        })?;
        d.manager = Some(manager);
        d.xdo(&["key", "--delay", "70", "alt+m"])?;
        Ok(d)
    }
    /// Change the label used by diagnostics without dropping shared state.
    pub fn scenario(&self, id: &str) {
        self.id.replace(id.to_owned());
    }
    /// Private home directory.
    pub fn home(&self) -> &Path {
        self.profile.root()
    }
    /// Create a child connected only to this display.
    pub fn command(&self, name: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut c = self.profile.command(name);
        c.env("DISPLAY", &self.display)
            .env("XAUTHORITY", &self.auth);
        c
    }
    fn has_wm(&self) -> Result<bool> {
        Ok(String::from_utf8(self.output(
            "xprop",
            &["-root", "_NET_SUPPORTING_WM_CHECK"],
            false,
        )?)?
        .contains("window id"))
    }
    fn output(&self, name: &str, args: &[&str], allow_empty: bool) -> Result<Vec<u8>> {
        // A regular temporary file cannot deadlock on a full output pipe.
        let mut out = tempfile::tempfile_in(self.home())?;
        let mut child = Owned::spawn(self.command(name).args(args).stdout(out.try_clone()?))?;
        let status = child.wait(TOOL)?;
        if !status.success() {
            if allow_empty && status.code() == Some(1) {
                return Ok(vec![]);
            }
            return Err(format!("{name} {args:?}: {status}").into());
        }
        out.rewind()?;
        let mut bytes = Vec::new();
        out.read_to_end(&mut bytes)?;
        Ok(bytes)
    }
    /// Run a bounded query against the suite-owned X server.
    pub fn xdo(&self, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8(self.output("xdotool", args, false)?)?
            .trim()
            .to_owned())
    }
    /// Active window ID. dwm and the application are the only clients.
    pub fn window(&self) -> Result<String> {
        self.xdo(&["getactivewindow"])
    }
    /// Wait for a predicate while observing the active process.
    pub fn wait(&self, label: &str, observe: impl FnMut() -> Result<bool>) -> Result {
        self.wait_for(label, WAIT, observe)
    }
    /// Wait with a scenario-specific deadline.
    pub fn wait_for(
        &self,
        label: &str,
        timeout: Duration,
        mut observe: impl FnMut() -> Result<bool>,
    ) -> Result {
        until(label, timeout, || {
            self.alive()?;
            let result = observe()?;
            self.alive()?;
            Ok(result)
        })
    }
    /// Reject an unexpected exit during a timed observation.
    pub fn alive(&self) -> Result {
        if let Some(app) = self.app.borrow_mut().as_mut() {
            app.alive()?
        }
        Ok(())
    }
    /// Process whose memory is being measured in the current session.
    pub fn app_pid(&self) -> Result<u32> {
        self.app
            .borrow()
            .as_ref()
            .map(Owned::pid)
            .ok_or_else(|| "no active application".into())
    }
    /// Explicit fault injection for the comparison only.
    pub fn interrupt(&self) -> Result {
        self.app
            .borrow_mut()
            .as_mut()
            .ok_or("no process")?
            .interrupt()
    }
    /// Run an application session and require a normal WM_DELETE_WINDOW exit.
    pub fn start<T>(
        &self,
        existing: Option<&Path>,
        body: impl FnOnce(&Self) -> Result<T>,
    ) -> Result<T> {
        self.start_with_env(existing, &[], body)
    }
    /// Launch a suite-specific configuration without changing global state.
    pub fn start_with_env<T>(
        &self,
        existing: Option<&Path>,
        overrides: &[(&str, &str)],
        body: impl FnOnce(&Self) -> Result<T>,
    ) -> Result<T> {
        self.launch(existing, &self.db, overrides, body)
    }
    /// Create a library in a dedicated subdirectory of the profile.
    pub fn create_at<T>(
        &self,
        db: &Path,
        overrides: &[(&str, &str)],
        body: impl FnOnce(&Self) -> Result<T>,
    ) -> Result<T> {
        if db.is_symlink()
            || !db
                .parent()
                .ok_or("no parent")?
                .canonicalize()?
                .starts_with(self.home())
        {
            return Err("external database".into());
        }
        self.launch(None, db, overrides, body)
    }
    fn launch<T>(
        &self,
        existing: Option<&Path>,
        db: &Path,
        overrides: &[(&str, &str)],
        body: impl FnOnce(&Self) -> Result<T>,
    ) -> Result<T> {
        if self.app.borrow().is_some() {
            return Err("nested application session".into());
        }
        let mut cmd = self.command(&self.binary);
        self.profile.override_app(&mut cmd, overrides)?;
        if let Some(db) = existing {
            if !db.canonicalize()?.starts_with(self.home()) {
                return Err("external database".into());
            }
            cmd.arg("--open-existing").arg(db);
        } else {
            cmd.arg(db);
        }
        let log = File::options()
            .create(true)
            .append(true)
            .open(self.reports.join("application.log"))?;
        cmd.stdout(log.try_clone()?).stderr(log);
        let app = Owned::spawn(&mut cmd)?;
        eprintln!("APP pid={}", app.pid());
        self.app.replace(Some(app));
        let result = (|| {
            self.wait_for("visible library window", self.startup, || {
                Ok(!self
                    .output(
                        "xdotool",
                        &["search", "--onlyvisible", "--name", "^Scrinium Bib - "],
                        true,
                    )?
                    .is_empty())
            })?;
            self.wait_for("rendered header", self.startup, || {
                self.varied(90, 18, 112, 28)
            })?;
            let result = body(self)?;
            self.key(&["alt+shift+c"])?;
            self.app
                .borrow_mut()
                .as_mut()
                .ok_or("missing application")?
                .close(Duration::from_secs(15))?;
            Ok(result)
        })();
        if let Err(e) = &result {
            self.failure(&format!("{e}"));
        }
        self.app.take();
        result
    }
    /// Keep the original error even when an image is unavailable.
    pub fn failure(&self, reason: &str) {
        let message = format!("FAIL {}: {reason}", self.id.borrow());
        eprintln!("{message}");
        if let Err(e) = fs::write(self.reports.join("failure.log"), message) {
            eprintln!("log: {e}")
        }
        match self
            .output("magick", &["import", "-window", "root", "png:-"], false)
            .and_then(|png| Ok(fs::write(self.reports.join("failure.png"), png)?))
        {
            Ok(()) => (),
            Err(e) => eprintln!("screenshot unavailable: {e}"),
        }
    }
    /// Read an RGB rectangle from the active window.
    pub fn pixels(&self, x: i32, y: i32, w: usize, h: usize) -> Result<Vec<u8>> {
        let rgb = self.output(
            "magick",
            &[
                "import",
                "-window",
                &self.window()?,
                "-crop",
                &format!("{w}x{h}+{x}+{y}"),
                "-depth",
                "8",
                "rgb:-",
            ],
            false,
        )?;
        if rgb.len() != w * h * 3 {
            return Err(format!("expected {w}x{h} RGB, observed {} bytes", rgb.len()).into());
        }
        Ok(rgb)
    }
    /// Test for a rendered region with more than 16 intensity values.
    pub fn varied(&self, x: i32, y: i32, w: usize, h: usize) -> Result<bool> {
        let mut seen = [false; 256];
        for b in self.pixels(x, y, w, h)? {
            seen[b as usize] = true;
        }
        Ok(seen.iter().filter(|v| **v).count() > 16)
    }
    /// Observe foreground ink in a region.
    pub fn dark(&self, x: i32, y: i32, w: usize, h: usize, threshold: u8) -> Result<bool> {
        Ok(self.pixels(x, y, w, h)?.iter().any(|b| *b < threshold))
    }
    /// Send one or more shortcuts.
    pub fn key(&self, keys: &[&str]) -> Result {
        self.focus()?;
        self.xdo(&[&["key", "--delay", "70"][..], keys].concat())?;
        Ok(())
    }
    fn focus(&self) -> Result {
        self.alive()?;
        let active = self.window()?;
        if active == "0" || self.xdo(&["getwindowfocus"])? != active {
            return Err(format!("active window {active} lacks focus").into());
        }
        Ok(())
    }
    /// Type text with the original inter-key delay.
    pub fn type_text(&self, value: &str) -> Result {
        self.focus()?;
        self.xdo(&["type", "--delay", "30", "--", value])?;
        Ok(())
    }
    fn button(&self, x: i32, y: i32, b: &str) -> Result {
        self.alive()?;
        self.xdo(&[
            "mousemove",
            "--window",
            &self.window()?,
            &x.to_string(),
            &y.to_string(),
            "click",
            b,
        ])?;
        Ok(())
    }
    /// Left click relative to the focused window.
    pub fn click(&self, x: i32, y: i32) -> Result {
        self.button(x, y, "1")
    }
    /// Open the context menu.
    pub fn right_click(&self, x: i32, y: i32) -> Result {
        self.button(x, y, "3")
    }
    /// Wait for the same enabled control in two consecutive frames.
    pub fn wait_stable<T: Eq>(
        &self,
        label: &str,
        mut read: impl FnMut() -> Result<Option<T>>,
    ) -> Result {
        let mut last = None;
        self.wait(label, || Ok(stable(&mut last, read()?)))
    }
    /// Wait for the requested clipboard text.
    pub fn copied(&self, label: &str, value: &str) -> Result {
        self.wait(label, || Ok(self.clipboard()? == value))
    }
    /// Wait until foreground ink appears in the rectangle.
    pub fn ink(&self, label: &str, x: i32, y: i32, w: usize, h: usize) -> Result {
        self.wait(label, || self.dark(x, y, w, h, 100))
    }
    /// Sample the part of the toolbar unaffected by its label.
    pub fn toolbar_background(&self) -> Result<Vec<u8>> {
        self.pixels(10, 6, 3, 3)
    }
    /// Open settings in the library.
    pub fn open_settings(&self) -> Result {
        self.click(1520, 31)
    }
    /// Open style manager from the library.
    pub fn open_style_manager(&self) -> Result {
        self.click(1386, 31)
    }
    /// Launch the preview and verify that a distinct window gains focus.
    pub fn open_manuscript_preview(&self, library: &str) -> Result {
        self.wait("menu closed", || Ok(!self.varied(1180, 179, 33, 16)?))?;
        self.click(1250, 30)?;
        self.wait("manuscript menu", || self.varied(1180, 179, 33, 16))?;
        self.click(1290, 185)?;
        self.wait("preview window", || Ok(self.window()? != library))
    }
    /// Detect red error text without assuming a particular font.
    pub fn error_visible(&self, x: i32, y: i32, w: usize, h: usize) -> Result<bool> {
        Ok(self
            .pixels(x, y, w, h)?
            .as_chunks::<3>()
            .0
            .iter()
            .any(|p| p[0].saturating_sub(p[2]) > 90))
    }
    /// Shift-click and release the modifier even on a failed click.
    pub fn shift_click(&self, x: i32, y: i32) -> Result {
        self.xdo(&["keydown", "Shift_L"])?;
        self.click(x, y)
            .and(self.xdo(&["keyup", "Shift_L"]).map(|_| ()))
    }
    /// Drag horizontally in the focused window.
    pub fn drag(&self, x1: i32, x2: i32, y: i32) -> Result {
        let window = self.window()?;
        let point = |x: i32| {
            self.xdo(&[
                "mousemove",
                "--window",
                &window,
                &x.to_string(),
                &y.to_string(),
            ])
        };
        point(x1)?;
        self.xdo(&["mousedown", "1"])?;
        point(x2).and(self.xdo(&["mouseup", "1"])).map(|_| ())
    }
    /// Set a sentinel or fixture value. Keep xclip in foreground mode.
    pub fn copy(&self, value: &str) -> Result {
        self.clip.take();
        self.wait_for("clipboard sentinel", TOOL, || {
            if self.clip.borrow().is_none() {
                let mut input = tempfile::tempfile_in(self.home())?;
                input.write_all(value.as_bytes())?;
                input.rewind()?;
                let clip = Owned::spawn(
                    self.command("xclip")
                        .args(["-selection", "clipboard", "-in", "-quiet"])
                        .stdin(input)
                        .stderr(Stdio::null()),
                )?;
                self.clip.replace(Some(clip));
            }
            let observed = self.clipboard()?;
            let exit = self
                .clip
                .borrow_mut()
                .as_mut()
                .ok_or("missing clipboard owner")?
                .poll()?
                .map(|s| s.success());
            match selection(exit, &observed, value)? {
                Selection::Ready => Ok(true),
                Selection::Wait => Ok(false),
                Selection::Reclaim => {
                    eprintln!("clipboard: previous write superseded the sentinel before input");
                    self.clip.take();
                    Ok(false)
                }
            }
        })
    }
    /// Read the private UTF-8 clipboard.
    pub fn clipboard(&self) -> Result<String> {
        Ok(String::from_utf8(self.output(
            "xclip",
            &["-selection", "clipboard", "-out", "-target", "UTF8_STRING"],
            true,
        )?)?)
    }
    /// Release clipboard and WM, then allow xvfb-run to clean up its server.
    pub fn finish(mut self) -> Result {
        let start = Instant::now();
        self.clip.take();
        self.manager.take();
        self.server.release_input();
        self.server.close(TOOL)?;
        eprintln!("cleanup_ms={}", start.elapsed().as_millis());
        Ok(())
    }
}

/// A transient or missing frame must not complete a wait.
pub fn stable<T: Eq>(previous: &mut Option<T>, next: Option<T>) -> bool {
    let same = next.is_some() && *previous == next;
    *previous = next;
    same
}

#[derive(Debug, PartialEq, Eq)]
enum Selection {
    Wait,
    Reclaim,
    Ready,
}

// xclip exits successfully if a late result from the previous action replaces
// its selection. Only re-arm before input, never after sending the shortcut.
fn selection(exit: Option<bool>, observed: &str, expected: &str) -> Result<Selection> {
    match exit {
        Some(false) => Err("xclip failed during selection acquisition".into()),
        Some(true) => Ok(Selection::Reclaim),
        None if observed == expected => Ok(Selection::Ready),
        None => Ok(Selection::Wait),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn losing_the_sentinel_before_input_requires_reacquisition() -> Result {
        assert_eq!(
            selection(Some(true), "previous", "pending")?,
            Selection::Reclaim
        );
        assert_eq!(
            selection(Some(true), "pending", "pending")?,
            Selection::Reclaim
        );
        assert!(selection(Some(false), "pending", "pending").is_err());
        assert_eq!(selection(None, "previous", "pending")?, Selection::Wait);
        assert_eq!(selection(None, "pending", "pending")?, Selection::Ready);
        Ok(())
    }
}
