//! One renderer process per open PDF. Only raster bytes, plain text and
//! page-local glyph bounds go to the caller.

pub mod queue;
pub mod reader;
use super::{
    child::{self, Managed, WorkerProgram},
    semantic::{
        Inference,
        jobs::{Change, Execution},
        pdf,
    },
};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use reference_pdf::{Document, Error as PdfError, MAX_CHARS, Reader};
use serde::{Deserialize, Serialize};

use reference_pdf::Glyph;
use std::time::{Duration, Instant};

pub const MAX_PIXELS: u32 = 4_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RenderTarget {
    pub width: u32,
    pub max_height: Option<u32>,
}

pub fn pixel_size(width: f32, height: f32, target: RenderTarget) -> Option<(u32, u32)> {
    if !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0. {
        return None;
    }
    let ratio = height as f64 / width as f64;
    let max_height = target.max_height.unwrap_or(4096).clamp(1, 4096) as f64;
    let w = (target.width.min(4096) as f64)
        .min((MAX_PIXELS as f64 / ratio).sqrt())
        .min(max_height / ratio)
        .max(1.);
    let h = (w * ratio).round().clamp(1., max_height) as u32;
    let w = w.round() as u32;
    Some((w, h.min(MAX_PIXELS / w)))
}

// Use full-resolution tiles for large width/zoom targets and for pages
// exceeding the raster budget. Page fit keeps its full uncapped preview.
pub fn preview_size(width: u32, height: u32, target: RenderTarget) -> (u32, u32) {
    let pixels = width * height;
    let wide = target.max_height.is_none() && pixels > 2_400_000;
    let capped =
        target.width > width + 1 && target.max_height.is_none_or(|limit| limit > height + 1);
    if wide || (pixels > 1_000_000 && capped) {
        (width.div_ceil(2), height.div_ceil(2))
    } else {
        (width, height)
    }
}

pub const THUMBNAIL: RenderTarget = RenderTarget {
    width: 504,
    max_height: Some(320),
};

pub const EDGE: u32 = 1000;
pub const MAX_AXIS: u32 = 32768;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Tile {
    pub page_width: u32,
    pub page_height: u32,
    pub x: u32,
    pub y: u32,
}

impl Tile {
    // Validate both untrusted worker replies and requests before any allocation.
    pub fn size(self) -> Option<(u32, u32)> {
        if self.page_width > MAX_AXIS
            || self.page_height > MAX_AXIS
            || self.x >= self.page_width
            || self.y >= self.page_height
            || !self.x.is_multiple_of(EDGE)
            || !self.y.is_multiple_of(EDGE)
        {
            return None;
        }
        Some((
            (self.page_width - self.x).min(EDGE),
            (self.page_height - self.y).min(EDGE),
        ))
    }
}
/// Render one physical page of a verified snapshot in the isolated worker.
/// The caller runs this off the UI thread. Do not retain the PDF or its text.
pub fn thumbnail(bytes: &[u8], page: usize) -> Result<(image::RgbaImage, usize), Failure> {
    thumbnail_with_program(bytes, page, WorkerProgram::default())
}

/// Render one preview using the host-selected PDF program.
pub fn thumbnail_with_program(
    bytes: &[u8],
    page: usize,
    program: WorkerProgram,
) -> Result<(image::RgbaImage, usize), Failure> {
    let process = Process::with_program(program);
    let result = Session::from_bytes(bytes, &process).and_then(|mut session| {
        let index = page
            .checked_sub(1)
            .filter(|i| *i < session.count)
            .ok_or(Failure::Damaged)?;
        let req = Request::Page {
            index,
            target: THUMBNAIL,
        };
        let (Reply::Image { width, height, .. }, pixels) = session.request(req, |n| {
            if n > 504 * 320 * 4 {
                return Err(Failure::TooLarge);
            }
            Ok(Vec::with_capacity(n))
        })?
        else {
            return Err(Failure::Damaged);
        };
        let image = image::RgbaImage::from_raw(width, height, pixels).ok_or(Failure::Damaged)?;
        Ok((image, session.count))
    });
    process.stop();
    result
}

fn draw_tile(document: &mut Reader<'_>, index: usize, tile: Tile) -> Result<Vec<u8>, Failure> {
    let (w, h) = tile.size().ok_or(Failure::TooLarge)?;
    Ok(document.render(
        index,
        (tile.page_width, tile.page_height),
        [tile.x, tile.y, w, h],
    )?)
}

const MAX_FILE: u64 = 256 * 1024 * 1024;
const MAX_FRAME: usize = 4_000_000;

/// Typed PDF worker failures for the reader and background indexer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Failure {
    Missing,
    TooLarge,
    Locked,
    Damaged,
    Stopped,
    /// No worker is configured or the selected program failed to launch.
    Worker,
}

impl From<io::Error> for Failure {
    fn from(_: io::Error) -> Self {
        Self::Stopped
    }
}

impl From<PdfError> for Failure {
    fn from(error: PdfError) -> Self {
        match error {
            PdfError::Damaged => Self::Damaged,
            PdfError::Locked => Self::Locked,
            PdfError::TooLarge => Self::TooLarge,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    Extract {
        index: usize,
    },
    Tile {
        index: usize,
        tile: Tile,
    },
    Page {
        index: usize,
        #[serde(flatten)]
        target: RenderTarget,
    },
    Find {
        term: String,
        start: usize,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Reply {
    Text {
        index: usize,
        text: String,
    },
    Tile(Tile),
    Ready(usize),
    Image {
        width: u32,
        height: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        glyph_size: Option<(u32, u32)>,
        text: String,
        glyphs: Vec<Glyph>,
    },
    Found(Option<usize>),
    Failed(Failure),
}

fn send(out: &mut impl Write, data: &impl Serialize) -> Result<(), Failure> {
    let bytes = serde_json::to_vec(data).map_err(|_| Failure::Stopped)?;
    if bytes.len() > MAX_FRAME {
        return Err(Failure::TooLarge);
    }
    out.write_all(&(bytes.len() as u32).to_le_bytes())?;
    out.write_all(&bytes)?;
    out.flush()?;
    Ok(())
}

fn receive<T: serde::de::DeserializeOwned>(input: &mut impl Read) -> Result<T, Failure> {
    let mut len = [0; 4];
    input.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(Failure::TooLarge);
    }
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(|_| Failure::Stopped)
}

fn process(document: &mut Reader<'_>, request: Request) -> Result<(Reply, Vec<u8>), Failure> {
    match request {
        Request::Extract { index } => Ok((
            Reply::Text {
                index,
                text: document.page_text(index)?,
            },
            Vec::new(),
        )),
        Request::Tile { index, tile } => Ok((Reply::Tile(tile), draw_tile(document, index, tile)?)),
        Request::Page { index, target } => {
            let (width, height) = document.dimensions(index)?;
            let (gw, gh) = pixel_size(width, height, target).ok_or(Failure::TooLarge)?;
            let (w, h) = preview_size(gw, gh, target);
            let pixels = document.render(index, (w, h), [0, 0, w, h])?;
            // Keep hit testing precise even while displaying a smaller preview.
            let glyphs = document.glyphs(index, (gw, gh))?;
            let text = glyphs.iter().map(|g| g.0).collect();
            Ok((
                Reply::Image {
                    width: w,
                    height: h,
                    glyph_size: ((gw, gh) != (w, h)).then_some((gw, gh)),
                    text,
                    glyphs,
                },
                pixels,
            ))
        }
        Request::Find { term, start } => {
            let page = start % document.count();
            let found = document.page_matches(&term, page)?.then_some(page);
            Ok((Reply::Found(found), Vec::new()))
        }
    }
}

fn serve(input: &mut impl Read, output: &mut impl Write) -> Result<(), Failure> {
    let len = receive::<u64>(input)?;
    if len > MAX_FILE {
        return Err(Failure::TooLarge);
    }
    let mut bytes = vec![0; len as usize];
    input.read_exact(&mut bytes)?;
    let pdf = Document::open(bytes)?;
    let mut reader = pdf.reader();
    send(output, &Reply::Ready(reader.count()))?;
    loop {
        let request = receive(input)?;
        let (reply, pixels) = process(&mut reader, request)?;
        send(output, &reply)?;
        output.write_all(&pixels)?;
        output.flush()?;
    }
}

pub fn child_main() {
    let mut output = io::stdout().lock();
    if let Err(error) = serve(&mut io::stdin().lock(), &mut output) {
        // The reader may already have closed the window.
        let _ = send(&mut output, &Reply::Failed(error));
    }
}

#[derive(Default, Clone)]
pub struct Process {
    child: Arc<Mutex<Option<Managed>>>,
    program: WorkerProgram,
    stopped: Arc<AtomicBool>,
}

impl Process {
    /// Bind this reader and its cancellation handle to a trusted PDF worker.
    pub fn with_program(program: WorkerProgram) -> Self {
        Self {
            program,
            ..Self::default()
        }
    }

    fn register(&self, child: Managed) -> Result<(), Failure> {
        // A close can race with spawn. Never publish a handle after cancellation.
        if let Ok(mut guard) = self.child.lock()
            && !self.stopped.load(Ordering::Acquire)
            && guard.is_none()
        {
            *guard = Some(child);
            return Ok(());
        }
        Err(Failure::Stopped)
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        if let Ok(mut guard) = self.child.lock() {
            drop(guard.take());
        }
    }

    // A blocked pipe cannot poll its caller's cancellation flag. A scoped
    // observer may borrow it safely, even if a page never returns.
    fn guard<T>(
        &self,
        cancelled: &AtomicBool,
        limit: Duration,
        op: impl FnOnce() -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        std::thread::scope(|scope| {
            let (end, rx) = std::sync::mpsc::channel::<()>();
            let started = Instant::now();
            std::thread::Builder::new()
                .name("pdf-cancel".into())
                .spawn_scoped(scope, move || {
                    while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                        rx.recv_timeout(Duration::from_millis(40))
                    {
                        if cancelled.load(Ordering::Acquire) || started.elapsed() >= limit {
                            self.stop();
                            return;
                        }
                    }
                })?;
            let result = op();
            drop(end);
            if cancelled.load(Ordering::Acquire) || started.elapsed() >= limit {
                Err(Failure::Stopped)
            } else {
                result
            }
        })
    }
}

// One watchdog per document. It sleeps indefinitely between requests.
struct Deadline(std::sync::mpsc::SyncSender<bool>);
impl Deadline {
    fn new(process: Process) -> Result<Self, Failure> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<bool>(2);
        std::thread::Builder::new()
            .name("pdf-deadline".into())
            .spawn(move || {
                let mut armed = true;
                loop {
                    armed = if armed {
                        match rx.recv_timeout(Duration::from_secs(45)) {
                            Ok(next) => next,
                            Err(_) => break,
                        }
                    } else if let Ok(next) = rx.recv() {
                        next
                    } else {
                        break;
                    };
                }
                process.stop();
            })?;
        Ok(Self(tx))
    }
    fn arm(&self, armed: bool) -> Result<(), Failure> {
        self.0.send(armed).map_err(|_| Failure::Stopped)
    }
}

pub struct Session {
    pub count: usize,
    deadline: Deadline,
    connection: Connection<std::process::ChildStdin, std::process::ChildStdout>,
}

// Keep framing and validation independent of subprocess management.
struct Connection<W, R> {
    count: usize,
    input: W,
    output: R,
}

// Validate both layers before passing worker-provided geometry to GPUI.
fn raster_bytes(width: u32, height: u32, glyphs: &[Glyph]) -> Result<usize, Failure> {
    let area = width
        .checked_mul(height)
        .filter(|n| *n > 0 && *n <= MAX_PIXELS)
        .ok_or(Failure::TooLarge)?;
    if glyphs.len() > MAX_CHARS {
        return Err(Failure::TooLarge);
    }
    for Glyph(ch, [left, top, right, bottom]) in glyphs.iter().copied() {
        if ch.is_whitespace() && [left, top, right, bottom] == [0; 4] {
            continue;
        }
        if left >= right || top >= bottom || right as u32 > width || bottom as u32 > height {
            return Err(Failure::Damaged);
        }
    }
    Ok((area * 4) as usize)
}

impl Session {
    pub fn start(path: &Path, process: &Process) -> Result<Self, Failure> {
        let file = std::fs::File::open(path).map_err(|_| Failure::Missing)?;
        let stat = file.metadata()?;
        if !stat.is_file() || stat.len() > MAX_FILE {
            return Err(Failure::TooLarge);
        }
        Self::start_stream(file, stat.len(), process)
    }

    pub fn from_bytes(bytes: &[u8], process: &Process) -> Result<Self, Failure> {
        Self::start_stream(bytes, bytes.len() as u64, process)
    }

    fn start_stream(data: impl Read, len: u64, process: &Process) -> Result<Self, Failure> {
        if len > MAX_FILE {
            return Err(Failure::TooLarge);
        }
        let deadline = Deadline::new(process.clone())?;
        let mut command = process.program.command().map_err(|_| Failure::Worker)?;
        command.arg("--pdf-render-worker");
        let (child, input, output) = child::spawn(command).map_err(|_| Failure::Worker)?;
        process.register(child)?;
        let connection = Connection::open(data, len, input, output)?;
        deadline.arm(false)?;
        Ok(Self {
            count: connection.count,
            deadline,
            connection,
        })
    }

    pub fn request(
        &mut self,
        request: Request,
        reserve: impl FnOnce(usize) -> Result<Vec<u8>, Failure>,
    ) -> Result<(Reply, Vec<u8>), Failure> {
        self.deadline.arm(true)?;
        let result = self.connection.exchange(request, reserve);
        self.deadline.arm(false)?;
        result
    }
}

impl<W: Write, R: Read> Connection<W, R> {
    fn open(data: impl Read, len: u64, mut input: W, mut output: R) -> Result<Self, Failure> {
        send(&mut input, &len)?;
        if io::copy(&mut data.take(len), &mut input)? != len {
            return Err(Failure::Damaged);
        }
        input.flush()?;
        let ready = receive(&mut output)?;
        match ready {
            Reply::Ready(count @ 1..=1_000_000) => Ok(Self {
                count,
                input,
                output,
            }),
            Reply::Failed(error) => Err(error),
            _ => Err(Failure::TooLarge),
        }
    }

    fn exchange(
        &mut self,
        request: Request,
        reserve: impl FnOnce(usize) -> Result<Vec<u8>, Failure>,
    ) -> Result<(Reply, Vec<u8>), Failure> {
        send(&mut self.input, &request)?;
        let reply = receive(&mut self.output)?;
        let bytes = match (&request, &reply) {
            (
                Request::Extract { index },
                Reply::Text {
                    index: returned,
                    text,
                },
            ) if index == returned && *index < self.count && text.chars().count() <= MAX_CHARS => {
                return Ok((reply, Vec::new()));
            }
            (Request::Tile { tile, .. }, Reply::Tile(returned)) if tile == returned => {
                let (width, height) = tile.size().ok_or(Failure::TooLarge)?;
                raster_bytes(width, height, &[])?
            }
            (
                Request::Page { target, .. },
                Reply::Image {
                    width,
                    height,
                    glyph_size,
                    glyphs,
                    ..
                },
            ) => {
                if let Some((gw, gh)) = *glyph_size {
                    raster_bytes(gw, gh, glyphs)?;
                    if preview_size(gw, gh, *target) != (*width, *height) {
                        return Err(Failure::Damaged);
                    }
                    raster_bytes(*width, *height, &[])?
                } else {
                    raster_bytes(*width, *height, glyphs)?
                }
            }
            (Request::Find { start, .. }, Reply::Found(page))
                if page.is_none_or(|index| index == start % self.count) =>
            {
                return Ok((reply, Vec::new()));
            }
            (_, Reply::Failed(error)) => return Err(*error),
            _ => return Err(Failure::Damaged),
        };
        let mut pixels = reserve(bytes)?;
        pixels.resize(bytes, 0);
        self.output.read_exact(&mut pixels)?;
        Ok((reply, pixels))
    }
}

/// Extract the exact verified snapshot without rasterizing it. Only call on a
/// background thread. A cancellation or failure discards this whole attachment.
pub fn extract_pages(bytes: &[u8], cancelled: &AtomicBool) -> Result<Vec<String>, Failure> {
    extract_with_program(bytes, cancelled, WorkerProgram::default())
}

/// Extract all pages using the host-selected PDF program, or return no pages on failure.
pub fn extract_with_program(
    bytes: &[u8],
    cancelled: &AtomicBool,
    program: WorkerProgram,
) -> Result<Vec<String>, Failure> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(Failure::Stopped);
    }
    let process = Process::with_program(program);
    let result = process.guard(cancelled, Duration::from_secs(300), || {
        Session::from_bytes(bytes, &process).and_then(|mut session| {
            collect_text(session.count, cancelled, |index| {
                match session.request(Request::Extract { index }, |_| Err(Failure::Damaged))? {
                    (Reply::Text { text, .. }, _) => Ok(text),
                    _ => Err(Failure::Damaged),
                }
            })
        })
    });
    process.stop();
    result
}

fn collect_text(
    count: usize,
    cancelled: &AtomicBool,
    mut extract: impl FnMut(usize) -> Result<String, Failure>,
) -> Result<Vec<String>, Failure> {
    // Bound the aggregate as well as the individual IPC frames. Empty pages
    // remain present so that indices and printed page labels never get mixed.
    let mut budget = 64_usize * 1024 * 1024;
    let mut pages = Vec::new();
    for index in 0..count {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Failure::Stopped);
        }
        let text = extract(index)?;
        budget = budget
            .checked_sub(text.len() + size_of::<String>())
            .ok_or(Failure::TooLarge)?;
        pages.push(text);
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(Failure::Stopped);
    }
    Ok(pages)
}

/// A host-selected native inference worker and PDF decoder. Clones share
/// coalescing and cancellation within each library. Dropping one never
/// interrupts a committed update.
#[derive(Clone)]
pub struct Indexing(Execution);

impl Default for Indexing {
    fn default() -> Self {
        Self(Execution::host(decode_index))
    }
}

impl Indexing {
    /// Use one trusted executable for both PDF extraction and native inference.
    pub fn new(program: WorkerProgram) -> Self {
        Self::with_decoder(program.clone(), move |bytes, stop| {
            decode_with_program(bytes, stop, program.clone())
        })
    }

    /// Supply an independent PDF adapter and a trusted native inference worker.
    pub fn with_decoder(
        program: WorkerProgram,
        decode: impl Fn(&[u8], &AtomicBool) -> Result<Vec<String>, pdf::Decode> + Send + Sync + 'static,
    ) -> Self {
        Self(Execution::new(program, Arc::new(decode)))
    }

    /// Run an interactive operation with the same inference worker.
    pub fn inference<'a>(&self, path: &'a Path) -> Inference<'a> {
        self.0.inference(path)
    }

    /// Extract a verified snapshot with this context's decoder.
    pub fn decode(&self, bytes: &[u8], stop: &AtomicBool) -> Result<Vec<String>, pdf::Decode> {
        self.0.decode(bytes, stop)
    }

    /// Retain this context until all pages of the queued change are complete.
    pub fn schedule(&self, path: &Path, change: Change) {
        self.0.enqueue(path, change);
    }

    /// Stop already queued work in this context for this library only.
    /// An unfinished batch and its import receipts remain available on restart.
    pub fn cancel(&self, path: &Path) {
        self.0.cancel(path);
    }
}

fn decode_with_program(
    bytes: &[u8],
    stop: &AtomicBool,
    program: WorkerProgram,
) -> Result<Vec<String>, pdf::Decode> {
    extract_with_program(bytes, stop, program).map_err(|error| match error {
        Failure::Locked => pdf::Decode::Locked,
        Failure::Stopped => pdf::Decode::Stopped,
        Failure::Worker => pdf::Decode::Unavailable,
        _ => pdf::Decode::Failed,
    })
}

/// Extract pages using the desktop host's PDF worker.
pub fn decode_index(bytes: &[u8], stop: &AtomicBool) -> Result<Vec<String>, pdf::Decode> {
    decode_with_program(bytes, stop, WorkerProgram::default())
}

/// Queue automatic indexing using the desktop host's worker entry points.
pub fn schedule_index(path: &Path, change: Change) {
    Indexing::default().schedule(path, change);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_worker_replies_are_rejected_before_requesting_memory() -> Result<(), Failure> {
        let mut response = Vec::new();
        send(&mut response, &Reply::Ready(2))?;
        send(
            &mut response,
            &Reply::Text {
                index: 1,
                text: "wrong page".into(),
            },
        )?;
        let mut commands = Vec::new();
        let mut link = Connection::open(&b"snapshot"[..], 8, &mut commands, response.as_slice())?;
        let mut allocated = false;
        let result = link.exchange(Request::Extract { index: 0 }, |_| {
            allocated = true;
            Ok(Vec::new())
        });
        assert!(matches!(result, Err(Failure::Damaged)));
        assert!(!allocated);
        let mut input = commands.as_slice();
        assert_eq!(receive::<u64>(&mut input)?, 8);
        assert_eq!(&input[..8], b"snapshot");
        assert!(matches!(
            receive::<Request>(&mut &input[8..])?,
            Request::Extract { index: 0 }
        ));
        Ok(())
    }

    #[test]
    fn short_snapshots_and_failed_handshakes_never_publish_a_session() -> Result<(), Failure> {
        let mut response = Vec::new();
        send(&mut response, &Reply::Failed(Failure::Locked))?;
        let open = |n| Connection::open(&b"test"[..], n, Vec::new(), response.as_slice());
        assert!(matches!(open(5), Err(Failure::Damaged)));
        assert!(matches!(open(4), Err(Failure::Locked)));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn perf_unresponsive_pdf_worker() -> Result<(), Box<dyn std::error::Error>> {
        use std::process::{Command, Stdio};
        use std::time::{Duration, Instant};
        for cancel in [true, false, true] {
            let process = Process::default();
            let stop = AtomicBool::new(false);
            let mut child = Command::new("sleep")
                .arg("10")
                .stdout(Stdio::piped())
                .spawn()?;
            let mut out = child.stdout.take().ok_or("missing pipe")?;
            process
                .register(Managed(child))
                .map_err(|_| "registration failed")?;
            let start = Instant::now();
            std::thread::scope(|scope| {
                let signal = &stop;
                scope.spawn(move || {
                    std::thread::sleep(Duration::from_millis(40));
                    signal.store(cancel, Ordering::Release);
                });
                let result = process.guard(&stop, Duration::from_millis(220), || {
                    receive::<Reply>(&mut out)
                });
                assert!(matches!(result, Err(Failure::Stopped)));
            });
            assert!(start.elapsed() < Duration::from_secs(2));
            assert!(process.child.lock().is_ok_and(|child| child.is_none()));
        }
        index_frame_returns_only_selectable_text_for_each_physical_page()
            .map_err(|_| "reader failed after cancellation")?;
        Ok(())
    }

    #[test]
    fn perf_large_pdf() -> Result<(), Failure> {
        let pdf = synthetic_pdf_with_padding(16 * 1024 * 1024);
        let mut input = Vec::new();
        send(&mut input, &(pdf.len() as u64))?;
        input.extend(pdf);
        send(&mut input, &Request::Extract { index: 0 })?;
        let mut output = Vec::new();
        assert_eq!(
            serve(&mut input.as_slice(), &mut output),
            Err(Failure::Stopped)
        );
        let mut replies = output.as_slice();
        assert!(matches!(receive(&mut replies)?, Reply::Ready(4)));
        assert!(matches!(receive(&mut replies)?,Reply::Text{index:0,text} if text=="First page"));
        let cancelled = AtomicBool::new(false);
        assert_eq!(
            collect_text(65, &cancelled, |_| Ok("a".repeat(1 << 20))),
            Err(Failure::TooLarge)
        );
        Ok(())
    }

    fn synthetic_pdf() -> Vec<u8> {
        synthetic_pdf_with_padding(0)
    }

    fn synthetic_pdf_with_padding(padding: usize) -> Vec<u8> {
        let mut bytes = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 12 0 R] /Count 4 /MediaBox [0 0 300 400] /Resources << /Font << /F 6 0 R /J 10 0 R >> >> >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /Contents 8 0 R >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /Contents 9 0 R >>".to_string(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
            stream("BT /F 23 Tf 35 245 Td (First page) Tj ET"),
            stream("1 0 0 rg 0 0 300 400 re f"),
            stream("BT /J 26 Tf 40 210 Td <65E5672C8A9E> Tj ET"),
            "<< /Type /Font /Subtype /Type0 /BaseFont /HeiseiKakuGo-W5 /Encoding /UniJIS-UTF16-H /DescendantFonts [11 0 R] >>".to_string(),
            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /HeiseiKakuGo-W5 /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 6 >> >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /CropBox [10 20 290 370] /Rotate 90 /Contents 7 0 R >>".to_string(),
        ];
        for (id, obj) in objects.iter().enumerate() {
            offsets.push(bytes.len());
            bytes.extend(format!("{} 0 obj\n{obj}\nendobj\n", id + 1).as_bytes());
        }
        bytes.resize(bytes.len() + padding, b' ');
        let position = bytes.len();
        let count = offsets.len() + 1;
        bytes.extend(format!("xref\n0 {count}\n0000000000 65535 f \n").as_bytes());
        for offset in offsets {
            bytes.extend(format!("{offset:010} 00000 n \n").as_bytes());
        }
        bytes.extend(
            format!("trailer << /Size {count} /Root 1 0 R >>\nstartxref\n{position}\n%%EOF\n")
                .as_bytes(),
        );
        bytes
    }

    fn stream(data: &str) -> String {
        format!("<< /Length {} >>\nstream\n{data}\nendstream", data.len())
    }

    #[test]
    fn index_frame_returns_only_selectable_text_for_each_physical_page() -> Result<(), Failure> {
        let bytes = synthetic_pdf();
        let mut requests = Vec::new();
        send(&mut requests, &bytes.len())?;
        requests.extend_from_slice(&bytes);
        for index in 0..4 {
            send(
                &mut requests,
                &serde_json::json!({"Extract": {"index": index}}),
            )?;
        }
        let mut replies = Vec::new();
        // EOF after the final page terminates the in-memory session.
        assert_eq!(
            serve(&mut requests.as_slice(), &mut replies),
            Err(Failure::Stopped)
        );
        let mut replies = replies.as_slice();
        assert!(matches!(receive(&mut replies)?, Reply::Ready(4)));
        for (index, text) in ["First page", "", "\u{65e5}\u{672c}\u{8a9e}", "First page"]
            .iter()
            .enumerate()
        {
            let reply = receive::<serde_json::Value>(&mut replies)?;
            assert_eq!(
                reply,
                serde_json::json!({"Text": {"index": index, "text": text}})
            );
        }
        assert!(replies.is_empty());
        Ok(())
    }

    #[test]
    fn cancelled_extraction_does_not_start_a_decoder_or_publish_partial_pages() {
        let cancelled = AtomicBool::new(true);
        assert_eq!(extract_pages(&[], &cancelled), Err(Failure::Stopped));
        cancelled.store(false, Ordering::Relaxed);
        let mut requests = Vec::new();
        let result = collect_text(3, &cancelled, |index| {
            requests.push(index);
            cancelled.store(true, Ordering::Relaxed);
            Ok("partial".into())
        });
        assert_eq!(result, Err(Failure::Stopped));
        assert_eq!(requests, [0]);
    }

    #[test]
    fn page_requests_keep_width_only_clients_and_round_trip_height() -> Result<(), Failure> {
        let legacy = serde_json::from_str::<Request>(r#"{"Page":{"index":0,"width":120}}"#)
            .map_err(|_| Failure::Damaged)?;
        assert!(matches!(
            legacy,
            Request::Page {
                index: 0,
                target: RenderTarget {
                    width: 120,
                    max_height: None
                }
            }
        ));
        let target = RenderTarget {
            width: 1500,
            max_height: Some(900),
        };
        let mut bytes = Vec::new();
        send(&mut bytes, &Request::Page { index: 2, target })?;
        let request = receive::<Request>(&mut bytes.as_slice())?;
        assert!(matches!(request, Request::Page { index: 2, target: value } if value == target));
        Ok(())
    }

    #[test]
    fn malformed_frames_and_excessive_lengths_are_rejected_before_allocating() {
        assert_eq!(
            receive::<usize>(&mut u32::MAX.to_le_bytes().as_slice()),
            Err(Failure::TooLarge)
        );
        assert_eq!(
            receive::<usize>(&mut [32, 0, 0, 0].as_slice()),
            Err(Failure::Stopped)
        );
        assert_eq!(
            raster_bytes(500, 700, &[Glyph('F', [20, 40, 501, 60])]),
            Err(Failure::Damaged)
        );
        assert_eq!(
            raster_bytes(500, 700, &vec![Glyph(' ', [0; 4]); MAX_CHARS + 1]),
            Err(Failure::TooLarge)
        );
        assert_eq!(
            raster_bytes(500, 700, &[Glyph('\n', [0; 4])]),
            Ok(1_400_000)
        );
    }

    #[test]
    fn search_yields_after_one_page_even_if_a_later_page_matches() -> Result<(), Failure> {
        let pdf = Document::open(synthetic_pdf())?;
        let mut reader = pdf.reader();
        let (reply, _) = process(
            &mut reader,
            Request::Find {
                term: "First".into(),
                start: 1,
            },
        )?;
        assert!(matches!(reply, Reply::Found(None)));
        Ok(())
    }

    #[test]
    fn renders_text_graphics_and_japanese_in_a_synthetic_pdf() -> Result<(), Failure> {
        let pdf = Document::open(synthetic_pdf())?;
        let mut document = pdf.reader();
        verify_tiles(&mut document)?;
        assert_eq!(document.count(), 4);
        for (index, expected) in ["First page", "", "\u{65e5}\u{672c}\u{8a9e}"]
            .iter()
            .enumerate()
        {
            let (reply, pixels) = process(
                &mut document,
                Request::Page {
                    index,
                    target: RenderTarget {
                        width: 600,
                        max_height: None,
                    },
                },
            )?;
            let Reply::Image {
                width,
                height,
                glyph_size: None,
                text,
                glyphs,
            } = reply
            else {
                return Err(Failure::Damaged);
            };
            assert_eq!((width, height), (600, 800));
            assert_eq!(text, *expected);
            assert_eq!(glyphs.iter().map(|g| g.0).collect::<String>(), *expected);
            if index == 0 {
                let [left, top, right, bottom] = glyphs[0].1;
                assert!(left <= 78 && right > 78 && top <= 291 && bottom > 291);
            }
            if index == 1 {
                assert_eq!(&pixels[0..4], &[0, 0, 255, 255]);
            } else {
                assert!(pixels.contains(&0));
            }
        }
        let (fitted, pixels) = process(
            &mut document,
            Request::Page {
                index: 0,
                target: RenderTarget {
                    width: 1000,
                    max_height: Some(400),
                },
            },
        )?;
        let Reply::Image {
            width,
            height,
            glyphs,
            ..
        } = fitted
        else {
            return Err(Failure::Damaged);
        };
        assert_eq!((width, height), (300, 400));
        assert_eq!(raster_bytes(width, height, &glyphs)?, pixels.len());
        let Glyph('F', [left, top, right, bottom]) = glyphs[0] else {
            return Err(Failure::Damaged);
        };
        assert!(left <= 39 && right > 39 && top <= 146 && bottom > 146);

        // A rotated and cropped copy of page one. Verify that the first
        // glyph overlays the visible ink after the page-to-device transform.
        let (reply, pixels) = process(
            &mut document,
            Request::Page {
                index: 3,
                target: RenderTarget {
                    width: 700,
                    max_height: None,
                },
            },
        )?;
        let Reply::Image {
            width,
            height,
            glyphs,
            ..
        } = reply
        else {
            return Err(Failure::Damaged);
        };
        assert_eq!((width, height), (700, 560));
        let Glyph('F', [left, top, right, bottom]) = glyphs[0] else {
            return Err(Failure::Damaged);
        };
        assert!(left < 470 && 470 < right && top < 60 && 60 < bottom);
        assert!((top..bottom).any(|y| {
            (left..right).any(|x| pixels[(y as usize * width as usize + x as usize) * 4] < 128)
        }));
        let (reply, _) = process(
            &mut document,
            Request::Find {
                term: "FIRST".into(),
                start: 4,
            },
        )?;
        assert!(matches!(reply, Reply::Found(Some(0))));
        assert!(Document::open(b"not a pdf".to_vec()).is_err());
        Ok(())
    }

    fn verify_tiles(document: &mut Reader<'_>) -> Result<(), Failure> {
        let target = RenderTarget {
            width: 4096,
            max_height: None,
        };
        let (reply, preview) = process(document, Request::Page { index: 0, target })?;
        let Reply::Image {
            width,
            height,
            glyph_size: Some((gw, gh)),
            glyphs,
            ..
        } = reply
        else {
            return Err(Failure::Damaged);
        };
        assert_eq!((width, height), (gw.div_ceil(2), gh.div_ceil(2)));
        assert_eq!(preview.len(), raster_bytes(width, height, &[])?);
        assert!(raster_bytes(gw, gh, &glyphs)? > 3 * preview.len());
        let Glyph('F', [left, top, right, bottom]) = glyphs[0] else {
            return Err(Failure::Damaged);
        };
        // Selection stays at the original resolution, even with a smaller preview.
        let x = (78 * gw / 600) as u16;
        let y = (291 * gh / 800) as u16;
        assert!(left <= x && x < right && top <= y && y < bottom);

        // A clipped render must reproduce page ink after crop and rotation.
        let tile = Tile {
            page_width: 2100,
            page_height: 1680,
            x: 1000,
            y: 0,
        };
        let tile_pixels = draw_tile(document, 3, tile)?;
        assert_eq!(tile_pixels.len(), 1000 * 1000 * 4);
        let reference = document.render(3, (2100, 1680), [0, 0, 2100, 1680])?;
        // A translated matrix can round an antialiased edge differently.
        // Measure the difference against the ink, excluding blank margins.
        let mut ink = 0u64;
        let mut error = 0u64;
        for y in 0..1000 {
            let from = (y * 2100 + 1000) * 4;
            for x in 0..1000 {
                let expected = reference[from + 4 * x];
                let actual = tile_pixels[y * 4000 + 4 * x];
                ink += u64::from(255 - expected);
                error += u64::from(actual.abs_diff(expected));
            }
        }
        assert!(
            ink > 0 && error * 100 < ink,
            "ink {ink}, difference {error}"
        );
        // At 2x display scale this would require over 89 million pixels
        // for the entire page. Only the visible tile should be allocated.
        let pixels = draw_tile(
            document,
            0,
            Tile {
                page_width: 8192,
                page_height: 10923,
                x: 1000,
                y: 4000,
            },
        )?;
        assert_eq!(pixels.len(), 1000 * 1000 * 4);
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[0] < 128));
        Ok(())
    }
}
