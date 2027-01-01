//! Measure file replacement and preview interactions on an isolated 540-pixel window.
use super::{
    framebuffer::Frame, lifetime::Lifetime, session::Session, word_many::memory_row,
    word_preview::memory,
};
use crate::{
    documents::manuscripts,
    driver::Desktop,
    environment::{ALLOCATOR_CONTROL, Profile, Result},
    pages::manuscripts::open_draft_preview,
};
use scrinium_qa::metrics::{distribution, retention};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    thread::sleep,
    time::{Duration, Instant},
};

const SAMPLES: usize = 3;
const SECOND: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Docx,
    Odt,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Self::Docx => "docx",
            Self::Odt => "odt",
        }
    }

    fn document(self, extra: &str) -> Result<Vec<u8>> {
        match self {
            Self::Docx => manuscripts::draft("Alpha", extra),
            Self::Odt => manuscripts::odt("Alpha", extra, None),
        }
    }
}

struct Options {
    binary: PathBuf,
    fixture: PathBuf,
    kind: Format,
    pages: Vec<usize>,
    saves: usize,
    cycles: usize,
    idle: u64,
    allocator: bool,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self> {
        let [binary, flags @ ..] = args else {
            return Err("word-screen BINARY [--fixture-binary DEBUG] [--odt] [--pages 10|100] [--saves N] [--cycles N] [--idle S] [--allocator-control]".into());
        };
        let mut options = Self {
            binary: binary.into(),
            fixture: binary.into(),
            kind: Format::Docx,
            pages: vec![10, 100],
            saves: SAMPLES,
            cycles: 1,
            idle: 1,
            allocator: false,
        };
        let mut flags = flags.iter();
        while let Some(flag) = flags.next() {
            let mut value = || flags.next().ok_or("missing option value");
            match flag.as_str() {
                "--fixture-binary" => options.fixture = value()?.into(),
                "--odt" => options.kind = Format::Odt,
                "--allocator-control" => options.allocator = true,
                "--pages" => {
                    let pages = value()?.parse()?;
                    if !matches!(pages, 10 | 100) {
                        return Err("expected 10 or 100 pages".into());
                    }
                    options.pages = vec![pages];
                }
                "--saves" => options.saves = value()?.parse()?,
                "--cycles" => options.cycles = value()?.parse()?,
                "--idle" => options.idle = value()?.parse()?,
                _ => return Err(format!("unknown word-screen option {flag}").into()),
            }
        }
        if options.idle == 0 || options.cycles == 0 || options.saves == 0 {
            return Err("idle, cycles and saves must be positive".into());
        }
        Ok(options)
    }
}

fn sample(kind: Format, count: usize, revised: bool) -> Result<Vec<u8>> {
    let mut extra = String::new();
    let mut paragraph = |text: &str, page_break: bool| {
        let line = match kind {
            Format::Odt => {
                let style = if page_break {
                    r#" text:style-name="Next""#
                } else {
                    ""
                };
                format!("<text:p{style}>{text}</text:p>")
            }
            Format::Docx => {
                let properties = if page_break {
                    "<w:pPr><w:pageBreakBefore/></w:pPr>"
                } else {
                    ""
                };
                format!("<w:p>{properties}<w:r><w:t>{text}</w:t></w:r></w:p>")
            }
        };
        extra.push_str(&line);
    };
    let lead = if revised {
        "After save this paragraph should reach well beyond the middle of the page."
    } else {
        "Original."
    };
    paragraph(lead, false);
    for page in 1..=count {
        if page > 1 {
            paragraph(
                &format!("Page {page} starts with a broad heading for the screen test."),
                true,
            );
        }
        for n in 1..=6 {
            paragraph(
                &format!(
                    "Paragraph {page}.{n} with text in two scripts. &#21407;&#31295;&#12398;&#30906;&#35469;."
                ),
                false,
            );
        }
    }
    kind.document(&extra)
}

fn verify_pages(binary: &Path, source: &[u8], count: usize) -> Result {
    let mut input = u32::try_from(source.len())?.to_le_bytes().to_vec();
    input.extend_from_slice(source);
    let atlas = manuscripts::worker(
        &Profile::new()?,
        binary,
        &["--docx-page-worker", "stream"],
        &input,
        90,
        true,
    )?;
    let pages = u32::from_le_bytes(atlas.get(4..8).ok_or("missing layout")?.try_into()?);
    if usize::try_from(pages)? != count {
        return Err(format!("fixture overflow: expected {count} pages, got {pages}").into());
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Original,
    Revised,
    NextPage,
    ActualSize,
}

fn detect(
    kind: Format,
    mut visible: impl FnMut(usize, usize, usize, usize) -> Result<bool>,
) -> Result<Option<View>> {
    // Frame::attach starts at the outer edge reported by xdotool. The client
    // starts one pixel inside dwm's border at (51, 61) on the private display.
    let mut has = |x: usize, y: usize, w, h| visible(x + 1, y + 1, w, h);
    // Writer has no default page margins. The second page's heading is wider
    // than the first line, and only the revised first page has a long lead.
    let (x, top, lead, zoom) = match kind {
        Format::Odt => (10, 52, 103, 220),
        Format::Docx => (71, 112, 199, 145),
    };
    if has(23, zoom, 40, 26)? {
        return Ok(Some(View::ActualSize));
    }
    if has(x + 190, top, 55, 11)? {
        return Ok(Some(View::NextPage));
    }
    if has(x, top, 60, 11)? && has(x, lead, 35, 11)? {
        return Ok(Some(if has(x + 160, lead, 80, 11)? {
            View::Revised
        } else {
            View::Original
        }));
    }
    Ok(None)
}

fn ink(pixels: &[u8]) -> bool {
    // Frame converts XWD BGRX to RGB. The established threshold uses blue.
    pixels.as_chunks::<3>().0.iter().any(|pixel| pixel[2] < 145)
}

fn tenth(value: f64) -> f64 {
    (value * 10.).round_ties_even() / 10.
}

fn positioned(geometry: &str) -> bool {
    ["X=50", "Y=60", "WIDTH=540", "HEIGHT=730"]
        .iter()
        .all(|&field| geometry.lines().any(|line| line == field))
}

struct Preview<'a> {
    desktop: &'a Desktop,
    frame: Frame,
    kind: Format,
}

impl<'a> Preview<'a> {
    fn open(d: &'a Desktop, library: &str, kind: Format) -> Result<Self> {
        open_draft_preview(d, library)?;
        sleep(Duration::from_millis(500));
        let id = d.window()?;
        d.xdo(&["mousemove", "--window", &id, "140", "200"])?;
        d.key(&["alt+shift+space"])?;
        d.xdo(&["windowsize", &id, "540", "730"])?;
        d.xdo(&["windowmove", &id, "50", "60"])?;
        // The manager applies moves asynchronously and can focus the library
        // during a resize. Attach only once the preview owns input again.
        d.wait("floating preview placement", || {
            Ok(positioned(&d.xdo(&[
                "getwindowgeometry",
                "--shell",
                &id,
            ])?))
        })?;
        d.xdo(&["mousemove", "--window", &id, "21", "509"])?;
        d.wait_stable("focused preview", || {
            if d.window()? == id && d.xdo(&["getwindowfocus"])? == id {
                return Ok(Some(()));
            }
            // Enter the floating client again without clicking in the document.
            d.xdo(&[
                "mousemove",
                "700",
                "600",
                "mousemove",
                "--window",
                &id,
                "21",
                "509",
            ])?;
            Ok(None)
        })?;
        let preview = Self {
            desktop: d,
            frame: Frame::attach(d)?,
            kind,
        };
        d.wait("fit manuscript width", || {
            Ok(preview.read()? == Some(View::Original))
        })?;
        sleep(SECOND);
        Ok(preview)
    }

    fn read(&self) -> Result<Option<View>> {
        detect(self.kind, |x, y, w, h| {
            Ok(ink(&self.frame.pixels(x, y, w, h)?))
        })
    }

    fn until(
        &self,
        target: View,
        action: impl FnOnce() -> Result,
        mut peak: Option<&mut Option<f64>>,
    ) -> Result<f64> {
        let start = Instant::now();
        action()?;
        let interval = Duration::from_millis(50);
        let mut next = start + interval;
        while start.elapsed() < Duration::from_secs(120) {
            self.desktop.alive()?;
            if self.read()? == Some(target) {
                return Ok(tenth(start.elapsed().as_secs_f64() * 1000.));
            }
            // Sampling the full process tree can exceed the reload time.
            if let Some(current) = peak.as_deref_mut()
                && Instant::now() >= next
            {
                if let Some(value) = memory(self.desktop.app_pid()?)?["worker_anon_mib"].as_f64() {
                    *current = Some(current.map_or(value, |prior| prior.max(value)));
                }
                next += interval;
            }
            sleep(Duration::from_millis(5));
        }
        Err(format!(
            "preview did not show {target:?}, observed {:?}",
            self.read()?
        )
        .into())
    }

    fn key(&self, name: &str, target: View) -> Result<f64> {
        self.until(
            target,
            || {
                self.desktop.xdo(&["key", "--delay", "1", name])?;
                Ok(())
            },
            None,
        )
    }

    fn measure(
        &self,
        path: &Path,
        count: usize,
        saves: usize,
        monitor: &mut Session,
        original: &[u8],
    ) -> Result<(Value, [u8; 32])> {
        let mut expected = Sha256::digest(original);
        let idle = memory_row(monitor.sample()?)?["total_mib"].clone();
        let mut state = View::Original;
        let mut capture = Vec::new();
        let mut visible = Vec::new();
        let mut peak = None;
        let pending = path.with_file_name(format!("pending.{}", self.kind.extension()));
        for index in 0..saves {
            if Sha256::digest(fs::read(path)?) != expected {
                return Err("preview changed the source before save".into());
            }
            let start = Instant::now();
            if self.read()? != Some(state) {
                return Err("baseline frame changed unexpectedly".into());
            }
            capture.push(tenth(start.elapsed().as_secs_f64() * 1000.));
            let revised = index % 2 == 0;
            let source = sample(self.kind, count, revised)?;
            fs::write(&pending, &source)?;
            expected = Sha256::digest(&source);
            state = if revised {
                View::Revised
            } else {
                View::Original
            };
            visible.push(self.until(state, || Ok(fs::rename(&pending, path)?), Some(&mut peak))?);
            if Sha256::digest(fs::read(path)?) != expected {
                return Err("preview changed a revision".into());
            }
        }
        let updated = memory_row(monitor.sample()?)?["total_mib"].clone();
        self.key("Page_Down", View::NextPage)?;
        self.key("Page_Up", state)?;
        sleep(SECOND);
        let after = memory_row(monitor.sample()?)?["total_mib"].clone();
        let mut turns = Vec::new();
        let mut zooms = Vec::new();
        for _ in 0..SAMPLES {
            turns.push(self.key("Page_Down", View::NextPage)?);
            self.key("Page_Up", state)?;
            zooms.push(self.key("ctrl+0", View::ActualSize)?);
            self.until(state, || self.desktop.click(465, 682), None)?;
        }
        let mut report = json!({"format":self.kind.extension(),"pages":count,"width_px":540});
        report["idle_anon_mib"] = idle;
        report["saving_app_anon_mib"] = json!(peak);
        report["updated_anon_mib"] = updated;
        report["preview_anon_mib"] = after;
        for (name, values) in [
            ("capture", capture),
            ("save_to_visible", visible),
            ("warm_page_down", turns),
            ("zoom_to_100", zooms),
        ] {
            let values = json!(values);
            let stats = distribution(&values)?;
            report["samples_ms"][name] = values;
            for key in ["median_ms", "p95_ms"] {
                report[key][name] = stats[key].clone();
            }
        }
        Ok((report, expected.into()))
    }
}

struct Observations<'a> {
    trace: &'a Path,
    baseline: Lifetime,
    monitor: Session,
    immediate: Vec<Value>,
    closed: Vec<Value>,
    remaining: i64,
    late: u64,
}

// Release builds do not write lifecycle traces. Preserve their timing output,
// while keeping subscription counts unknown so regular QA cannot mark a pass.
fn lifetime(path: &Path) -> Result<Lifetime> {
    if path.try_exists()? {
        Lifetime::read(path)
    } else {
        Ok(Lifetime::default())
    }
}

fn resources(
    baseline: Lifetime,
    events: Lifetime,
    cycles: usize,
    remaining: i64,
    late: u64,
) -> Result<Value> {
    let opened = events.attached - baseline.attached;
    let residual = (opened >= i64::try_from(cycles)?)
        .then_some(remaining.max((events.live - baseline.live).abs()));
    Ok(
        json!({"subscriptions":opened,"remaining_subscriptions":residual,"owned_workers_after_deadline":late}),
    )
}

fn workers(row: &Value) -> Result<u64> {
    row["descendants"]
        .as_u64()
        .ok_or_else(|| "missing process observation".into())
}

impl Observations<'_> {
    fn close(&mut self, d: &Desktop, library: &str, path: &Path, expected: &[u8]) -> Result {
        self.monitor.sample()?;
        d.key(&["Escape"])?;
        d.wait("closed manuscript preview", || Ok(d.window()? == library))?;
        let start = Instant::now();
        self.immediate.push(self.monitor.sample()?);
        sleep(SECOND.saturating_sub(start.elapsed()));
        let mut row = memory_row(self.monitor.sample()?)?;
        self.closed.push(row.clone());
        if Sha256::digest(fs::read(path)?).as_slice() != expected {
            return Err("preview changed the source".into());
        }
        loop {
            let delta = lifetime(self.trace)?.live - self.baseline.live;
            let count = workers(&row)?;
            if (count == 0 && delta == 0) || start.elapsed() >= Duration::from_secs(5) {
                self.remaining = self.remaining.max(delta.abs());
                self.late = self.late.max(count);
                return Ok(());
            }
            sleep(Duration::from_millis(100));
            row = self.monitor.sample()?;
        }
    }

    fn finish(mut self, mut report: Value, options: &Options) -> Result<Value> {
        let values = |name: &str| {
            self.closed
                .iter()
                .map(|row| row[name].clone())
                .collect::<Value>()
        };
        report["closed_anon_mib"] =
            self.closed.first().ok_or("missing close observation")?["total_mib"].clone();
        report["after_each_close_mib"] = values("total_mib");
        report["app_after_each_close_mib"] = values("app_mib");
        report["children_after_each_close"] = values("children");
        report["retention"] = retention(
            &report["app_after_each_close_mib"],
            &report["children_after_each_close"],
        )?;
        sleep(Duration::from_secs(options.idle - 1));
        let end = memory_row(self.monitor.sample()?)?;
        report["resources"] = resources(
            self.baseline,
            lifetime(self.trace)?,
            options.cycles,
            self.remaining,
            self.late.max(workers(&end)?),
        )?;
        report["idle_after_close_s"] = options.idle.into();
        report["after_last_idle_mib"] = end["total_mib"].clone();
        report["after_last_idle_app_mib"] = end["app_mib"].clone();
        report["after_last_idle_children"] = end["children"].clone();
        report["immediate"] = self.immediate.into();
        report["after_each_close"] = self.closed.into();
        report["after_idle"] = end;
        Ok(report)
    }
}

fn exercise(d: &Desktop, options: &Options, path: &Path, count: usize) -> Result<Value> {
    let source = sample(options.kind, count, false)?;
    fs::write(path, &source)?;
    verify_pages(&d.binary, &source, count)?;
    let root = path.parent().ok_or("missing fixture directory")?;
    let config = root.join("config");
    let trace = root.join(format!("trace-{count}.txt"));
    let mut env = vec![
        (
            "SCRINIUM_CONFIG_DIR",
            config.to_str().ok_or("invalid config path")?,
        ),
        (
            "SCRINIUM_PERF_TRACE",
            trace.to_str().ok_or("invalid trace path")?,
        ),
    ];
    if options.allocator {
        env.push(("GLIBC_TUNABLES", ALLOCATOR_CONTROL));
    }
    d.start_with_env(Some(&root.join("library.sqlite3")), &env, |d| {
        let library = d.window()?;
        let mut monitor = Session::new(d.app_pid()?)?;
        let first = monitor.sample()?;
        sleep(Duration::from_millis(500));
        let steady = memory_row(monitor.sample()?)?;
        let before = &steady["total_mib"];
        let mut observations = Observations {
            trace: &trace,
            baseline: lifetime(&trace)?,
            monitor,
            immediate: vec![],
            closed: vec![],
            remaining: 0,
            late: 0,
        };
        let (mut report, expected) = Preview::open(d, &library, options.kind)?.measure(
            path,
            count,
            options.saves,
            &mut observations.monitor,
            &source,
        )?;
        report["allocator_control"] = json!(options.allocator.then_some(ALLOCATOR_CONTROL));
        report["library_anon_mib"] = before.clone();
        report["anon_delta_mib"] = json!(
            report["preview_anon_mib"]
                .as_f64()
                .zip(before.as_f64())
                .map(|(after, start)| tenth(after - start))
        );
        report["first"] = first;
        report["steady"] = steady;
        observations.close(d, &library, path, &expected)?;
        for _ in 1..options.cycles {
            let original = sample(options.kind, count, false)?;
            let expected = Sha256::digest(&original);
            fs::write(path, &original)?;
            Preview::open(d, &library, options.kind)?;
            observations.close(d, &library, path, &expected)?;
        }
        observations.finish(report, options)
    })
}

fn launch(d: &Desktop, options: &Options) -> Result<Vec<Value>> {
    let root = d.home().join("bench");
    fs::create_dir(&root)?;
    let path = root.join(format!("original.{}", options.kind.extension()));
    fs::write(&path, options.kind.document("")?)?;
    manuscripts::publish(&options.fixture.canonicalize()?, &path)?;
    options
        .pages
        .iter()
        .map(|count| exercise(d, options, &path, *count))
        .collect()
}

/// Run a managed Word or Writer project with the requested preview and close samples.
pub fn run(args: &[String]) -> Result {
    let options = Options::parse(args)?;
    let d = Desktop::measured(
        &options.binary,
        Path::new("target/e2e/word-screen"),
        Duration::from_secs(25),
    )?;
    d.scenario(match options.kind {
        Format::Docx => "M01-docx",
        Format::Odt => "M01-odt",
    });
    let result = launch(&d, &options);
    let finished = d.finish();
    let reports = result?;
    finished?;
    for report in reports {
        println!("{report}");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
