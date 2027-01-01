//! Read one local attachment independently or beside an extraction form.

mod capture;
mod renderer;
mod selection;
mod tiles;

/// Run just the isolated decoder before starting GPUI.
pub(crate) fn render_worker() {
    renderer::child_main();
}

const MAX_PIXELS: u32 = 4_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct RenderTarget {
    width: u32,
    max_height: Option<u32>,
}

fn pixel_size(width: f32, height: f32, target: RenderTarget) -> Option<(u32, u32)> {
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
fn preview_size(width: u32, height: u32, target: RenderTarget) -> (u32, u32) {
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

const THUMBNAIL: RenderTarget = RenderTarget {
    width: 504,
    max_height: Some(320),
};

fn page_index(input: &str, total: usize) -> Option<usize> {
    input
        .trim()
        .parse::<usize>()
        .ok()?
        .checked_sub(1)
        .filter(|n| *n < total)
}

#[derive(Default)]
struct Pages {
    visible: std::ops::Range<usize>,
}

impl Pages {
    fn request(&mut self, visible: std::ops::Range<usize>) -> Vec<usize> {
        let new = visible.clone().filter(|i| !self.wanted(*i)).collect();
        self.visible = visible;
        new
    }
    fn wanted(&self, index: usize) -> bool {
        self.visible.contains(&index)
    }
}

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Weak};

pub(crate) use self::capture::{CaptureEvent, reader};
pub(crate) use self::renderer::{Failure, extract_pages};
use self::renderer::{Process, Reply, Request, Session};
pub(crate) use self::selection::Capture;
use self::selection::{Layer, Selection};
use crate::ui::label;
use crate::ui::theme::rgb;
use gpui::{
    App, Bounds, Context, Div, Entity, ListAlignment, ListOffset, ListState, RenderImage, Task,
    Window, WindowBounds, WindowOptions, div, img, list, prelude::*, px, size,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    v_flex,
};
use reference_pdf::matched_text;

type Response = (usize, RenderTarget, Reply, Vec<u8>);
type PixelBuffer = Result<Vec<u8>, Failure>;

enum ReaderEvent {
    Reserve(usize),
    Reply(Response),
    Found(Weak<()>, Option<usize>),
}

// The reader handles one page at a time. The reply sender belongs only to
// the UI task, so closing the window cancels even a queued reservation.
fn reserve_pixels(
    events: &async_channel::Sender<ReaderEvent>,
    buffers: &std::sync::mpsc::Receiver<PixelBuffer>,
    bytes: usize,
) -> PixelBuffer {
    events
        .send_blocking(ReaderEvent::Reserve(bytes))
        .map_err(|_| Failure::Stopped)?;
    buffers.recv().map_err(|_| Failure::Stopped)?
}

// Keep the search cursor in the parent. A new viewport request can run
// between any two pages, without duplicating the PDF in another process.
struct Search {
    token: Weak<()>,
    term: String,
    pages: std::ops::Range<usize>,
}

impl Search {
    fn new(token: Weak<()>, term: String, start: usize, count: usize) -> Self {
        let start = start % count;
        Self {
            token,
            term,
            pages: start..start + count,
        }
    }

    fn next(&mut self) -> Option<Request> {
        if self.token.strong_count() == 0 {
            return None;
        }
        Some(Request::Find {
            term: self.term.clone(),
            start: self.pages.next()?,
        })
    }
}

fn current_search(token: &Weak<()>, active: &Option<Arc<()>>) -> bool {
    active
        .as_ref()
        .is_some_and(|id| token.ptr_eq(&Arc::downgrade(id)))
}

#[derive(Clone)]
enum Source {
    Local(PathBuf),
    Verified(Arc<[u8]>),
}

impl Source {
    fn embedded(&self) -> bool {
        matches!(self, Self::Verified(_))
    }
}

fn serve_requests(
    source: Source,
    process: &Process,
    requests: async_channel::Receiver<(Request, std::sync::Weak<()>)>,
    events: &async_channel::Sender<ReaderEvent>,
    buffers: std::sync::mpsc::Receiver<PixelBuffer>,
) -> Result<(), Failure> {
    let mut session = match source {
        Source::Local(path) => Session::start(&path, process)?,
        Source::Verified(bytes) => Session::from_bytes(&bytes, process)?,
    };
    events
        .send_blocking(ReaderEvent::Reply((
            0,
            RenderTarget::default(),
            Reply::Ready(session.count),
            Vec::new(),
        )))
        .map_err(|_| Failure::Stopped)?;
    let mut pending: Option<Search> = None;
    loop {
        let command = if let Some(search) = pending.as_mut() {
            match requests.try_recv() {
                Ok(command) => command,
                Err(async_channel::TryRecvError::Closed) => break,
                Err(async_channel::TryRecvError::Empty) => {
                    let Some(page) = search.next() else {
                        pending = None;
                        continue;
                    };
                    let (Reply::Found(found), _) =
                        session.request(page, |_| Err(Failure::Stopped))?
                    else {
                        return Err(Failure::Damaged);
                    };
                    if found.is_some() || search.pages.is_empty() {
                        if events
                            .send_blocking(ReaderEvent::Found(search.token.clone(), found))
                            .is_err()
                        {
                            break;
                        }
                        pending = None;
                    }
                    continue;
                }
            }
        } else if let Ok(command) = requests.recv_blocking() {
            command
        } else {
            break;
        };
        let (request, token) = command;
        if token.strong_count() == 0 {
            continue;
        }
        let (index, target) = match &request {
            Request::Page { index, target } => (*index, *target),
            Request::Tile { index, .. } => (*index, RenderTarget::default()),
            Request::Extract { .. } => return Err(Failure::Damaged),
            Request::Find { term, start } => {
                pending = Some(Search::new(token, term.clone(), *start, session.count));
                continue;
            }
        };
        let (result, pixels) =
            session.request(request, |bytes| reserve_pixels(events, &buffers, bytes))?;
        if token.strong_count() > 0
            && events
                .send_blocking(ReaderEvent::Reply((index, target, result, pixels)))
                .is_err()
        {
            break;
        }
    }
    Ok(())
}

struct Raster {
    image: Arc<RenderImage>,
    preview_size: (u32, u32),
    tiles: tiles::Tiles,
    ratio: f32,
    text: String,
    layer: Arc<Layer>,
}

#[derive(Clone, Copy, PartialEq)]
enum Scale {
    Width,
    Page,
    Zoom(f32),
}

impl Scale {
    fn target(self, width: f32, height: f32, scale: f32) -> RenderTarget {
        // Page fit is constrained by both dimensions. The worker knows each
        // page's aspect ratio, including mixed portrait/landscape documents.
        RenderTarget {
            width: (width * scale).ceil() as u32,
            max_height: (self == Self::Page).then(|| (height * scale).ceil() as u32),
        }
    }

    fn display_width(self, width: f32, height: f32, ratio: f32) -> f32 {
        if self == Self::Page {
            width.min(height / ratio)
        } else {
            width
        }
    }
}

// Do not let the list clamp a jump to the final page back into the
// preceding one while an image is pending or shorter than the viewport.
fn slot_height(height: f32, image: Option<f32>) -> f32 {
    height.max(image.unwrap_or_default()) + 12.
}

fn page_range(
    current: usize,
    count: usize,
    height: f32,
    offset: f32,
    image: Option<f32>,
) -> std::ops::Range<usize> {
    // Wait for actual page geometry, then prefetch one viewport ahead.
    let near_end = image.is_some() && slot_height(height, image) <= offset + 2. * height;
    current..(current + 1 + usize::from(near_end)).min(count)
}

#[derive(Default)]
struct Positions(Vec<(PathBuf, usize)>);
impl gpui::Global for Positions {}

/// A stand-alone reading window or embedded read-only extraction view.
pub(crate) struct Reader {
    source: Source,
    viewport: Option<gpui::Size<gpui::Pixels>>,
    process: Process,
    task: Option<Task<()>>,
    commands: async_channel::Sender<(Request, std::sync::Weak<()>)>,
    pending: BTreeMap<usize, Arc<()>>,
    cache: BTreeMap<usize, Raster>,
    pages: Pages,
    count: usize,
    current: usize,
    target: RenderTarget,
    scale: Scale,
    list: ListState,
    document_focus: gpui::FocusHandle,
    selection: Option<Selection>,
    search_hit: Option<Selection>,
    number: Entity<InputState>,
    search: Entity<InputState>,
    text: Entity<TextareaState>,
    show_text: bool,
    finding: Option<Arc<()>>,
    term: String,
    status: Option<&'static str>,
    error: Option<Failure>,
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.process.stop();
    }
}

/// Render one physical page of a verified snapshot in the isolated worker.
/// The caller runs this off the UI thread. Do not retain the PDF or its text.
pub(crate) fn thumbnail(bytes: &[u8], page: usize) -> Result<(image::RgbaImage, usize), Failure> {
    let process = Process::default();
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

/// Open a validated, existing local PDF in its own reading window.
pub(crate) fn open_pdf(path: PathBuf, cx: &mut App) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1050.), px(820.)),
            cx,
        ))),
        window_min_size: Some(size(px(740.), px(520.))),
        ..crate::ui::window_options()
    };
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let open = crate::ui::dock::open(options, name, cx, move |window, cx| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        window.set_window_title(&format!("{name}  |  Scrinium Bib"));
        cx.new(|cx| Reader::new(Source::Local(path), window, cx))
    });
    cx.spawn(async move |_| {
        if open.await.is_err() {
            eprintln!("Cannot open PDF viewer window.");
        }
    })
    .detach();
}

impl Reader {
    fn new(source: Source, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Extraction keeps its containing window alive while replacing readers.
        cx.on_release(|this, cx| {
            for (_, page) in std::mem::take(&mut this.cache) {
                page.tiles.discard(cx);
                cx.drop_image(page.image, None);
            }
        })
        .detach();
        if !source.embedded() {
            crate::ui::dismiss::on_escape(window, cx, |this, window, cx| {
                if this.selection.take().is_some() {
                    cx.notify();
                } else {
                    crate::ui::dock::close(window, cx);
                }
            });
        }
        let number = cx.new(|cx| InputState::new(window, cx));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(label("pdf-search")));
        let text = cx.new(|cx| TextareaState::new(window, cx).placeholder(label("pdf-no-text")));
        cx.subscribe_in(
            &number,
            window,
            |this, input, event: &InputEvent, window, cx| {
                let value = input.read(cx);
                if matches!(event, InputEvent::PressEnter { .. })
                    && !value.is_composing()
                    && let Some(n) = page_index(&value.value(), this.count)
                {
                    this.jump(n, window, cx);
                }
            },
        )
        .detach();
        cx.subscribe_in(&search, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.find(cx);
            } else if matches!(event, InputEvent::Change) {
                this.cancel_search(cx);
            }
        })
        .detach();
        let current = match &source {
            Source::Verified(_) => 0,
            Source::Local(path) => cx
                .default_global::<Positions>()
                .0
                .iter()
                .find(|(file, _)| file == path)
                .map(|(_, index)| *index)
                .unwrap_or_default(),
        };
        let mut this = Self {
            source,
            viewport: None,
            number,
            search,
            text,
            process: Process::default(),
            task: None,
            commands: async_channel::bounded(1).0,
            pending: BTreeMap::new(),
            cache: BTreeMap::new(),
            pages: Pages::default(),
            count: 0,
            current,
            target: RenderTarget::default(),
            scale: Scale::Page,
            // Measure the adjacent page even when a fitted page fills the viewport.
            list: ListState::new(0, ListAlignment::Top, px(900.)),
            document_focus: cx.focus_handle(),
            selection: None,
            search_hit: None,
            show_text: false,
            finding: None,
            term: String::new(),
            status: None,
            error: None,
        };
        this.reload(window, cx);
        this
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.task.take();
        self.process.stop();
        self.process = Process::default();
        self.selection = None;
        self.clear(window, cx);
        self.error = None;
        self.count = 0;
        self.target = RenderTarget::default();
        self.term.clear();
        self.finding = None;
        self.status = None;
        let (tx, rx) = async_channel::unbounded();
        self.commands = tx;
        let (events, receiver) = async_channel::bounded(1);
        let (reserved, buffers) = std::sync::mpsc::channel();
        let source = self.source.clone();
        let process = self.process.clone();
        if std::thread::Builder::new()
            .name("pdf".into())
            .spawn(move || {
                if let Err(error) = serve_requests(source, &process, rx, &events, buffers) {
                    // Closing the reading window drops the receiver.
                    let _ = events.send_blocking(ReaderEvent::Reply((
                        0,
                        RenderTarget::default(),
                        Reply::Failed(error),
                        Vec::new(),
                    )));
                }
                process.stop();
            })
            .is_err()
        {
            self.error = Some(Failure::Stopped);
        }
        self.task = Some(cx.spawn_in(window, async move |view, cx| {
            while let Ok(event) = receiver.recv().await {
                let (event, search) = match event {
                    ReaderEvent::Reply(reply) => (reply, None),
                    ReaderEvent::Found(token, page) => (
                        (0, RenderTarget::default(), Reply::Found(page), Vec::new()),
                        Some(token),
                    ),
                    ReaderEvent::Reserve(bytes) => {
                        // Reuse the long-lived display thread's allocator arena.
                        // The PDF thread still validates, fills and reads all bytes.
                        let mut pixels = Vec::new();
                        let result = pixels
                            .try_reserve_exact(bytes)
                            .map(|()| pixels)
                            .map_err(|_| Failure::TooLarge);
                        if reserved.send(result).is_err() {
                            break;
                        }
                        continue;
                    }
                };
                if view
                    .update_in(cx, |this, window, cx| {
                        // Cancellation may have happened after the reply was queued.
                        if search
                            .as_ref()
                            .is_none_or(|token| current_search(token, &this.finding))
                        {
                            this.receive(event, window, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pages = Pages::default();
        self.pending.clear();
        for (_, mut page) in std::mem::take(&mut self.cache) {
            page.tiles.release(window, cx);
            cx.drop_image(page.image, Some(window));
        }
        self.sync_text(window, cx);
    }

    fn receive(
        &mut self,
        (index, target, reply, pixels): Response,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match reply {
            Reply::Text { .. } => self.error = Some(Failure::Damaged),
            Reply::Ready(count) => {
                self.count = count;
                self.list.reset_with_uniform_height(
                    count,
                    px(slot_height(self.content_height(window), None)),
                );
                if self.source.embedded() && self.current >= count {
                    self.selection = None;
                    self.status = Some("pdf-range-lost");
                }
                self.jump(self.current.min(count - 1), window, cx);
            }
            Reply::Failed(error) => {
                self.selection = None;
                self.search_hit = None;
                self.error = Some(error);
                self.finding = None;
            }
            Reply::Found(found) => {
                if self.finding.take().is_none() {
                    return;
                }
                if let Some(index) = found.filter(|i| *i < self.count) {
                    self.show_text = !self.source.embedded();
                    self.selection = None;
                    self.status = None;
                    self.jump(index, window, cx);
                } else {
                    self.status = Some("pdf-no-match");
                }
            }
            Reply::Tile(tile) => {
                let Some(page) = self.cache.get_mut(&index) else {
                    return;
                };
                match page.tiles.complete(tile, pixels) {
                    Ok(true) => {}
                    Ok(false) => return,
                    Err(error) => self.error = Some(error),
                }
            }
            Reply::Image {
                width,
                height,
                glyph_size,
                text,
                glyphs,
            } => {
                if !self.pages.wanted(index) || target != self.target {
                    return;
                }
                self.pending.remove(&index);
                let Some(data) = image::RgbaImage::from_raw(width, height, pixels) else {
                    self.error = Some(Failure::Damaged);
                    cx.notify();
                    return;
                };
                // GPUI RenderImage expects BGRA.
                let image = Arc::new(RenderImage::new([image::Frame::new(data)]));
                let preview_size = (width, height);
                let (width, height) = glyph_size.unwrap_or(preview_size);
                self.cache.insert(
                    index,
                    Raster {
                        image,
                        preview_size,
                        tiles: tiles::Tiles::default(),
                        ratio: height as f32 / width as f32,
                        text,
                        layer: Arc::new(Layer {
                            width,
                            height,
                            glyphs,
                        }),
                    },
                );
                self.list.remeasure_items(index..index + 1);
                if index == self.current {
                    self.sync_text(window, cx);
                }
            }
        }
        cx.notify();
    }

    fn sync_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self
            .cache
            .get(&self.current)
            .map(|p| p.text.as_str())
            .unwrap_or("");
        let hit = matched_text(text, &self.term);
        self.search_hit = hit
            .as_ref()
            .and_then(|range| Selection::from_match(self.current, text, range));
        self.text.update(cx, |field, cx| {
            field.set_value(text.replace('\u{c}', "\n"), window, cx);
            if let Some(range) = hit {
                field.set_selected_range_with_direction(range, false, cx);
            }
        });
    }

    fn jump(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.count {
            return;
        }
        self.list.scroll_to(ListOffset {
            item_ix: index,
            offset_in_item: px(0.),
        });
        self.set_page(index, window, cx);
        cx.notify();
    }

    fn set_page(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.current != index && self.finding.is_some() {
            self.cancel_search(cx);
        }
        if self.current != index
            && self.selection.and_then(Selection::completed_page) != Some(index)
        {
            self.selection = None;
        }
        self.current = index;
        // Reading history stays in memory for this application session only.
        if let Source::Local(path) = &self.source {
            let positions = &mut cx.default_global::<Positions>().0;
            positions.retain(|(file, _)| file != path);
            positions.insert(0, (path.clone(), index));
            positions.truncate(32);
        }
        self.number.update(cx, |input, cx| {
            input.set_value((index + 1).to_string(), window, cx)
        });
        self.sync_text(window, cx);
    }

    fn cancel_search(&mut self, cx: &mut Context<Self>) {
        self.finding = None;
        self.term.clear();
        self.search_hit = None;
        self.status = None;
        cx.notify();
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let input = self.search.read(cx);
        if input.is_composing() || self.count == 0 || self.finding.is_some() {
            return;
        }
        let term = input.value().trim().to_owned();
        if term.is_empty() {
            return;
        }
        let start = self.current + usize::from(term == self.term);
        self.term = term.clone();
        let token = Arc::new(());
        if self
            .commands
            .try_send((Request::Find { term, start }, Arc::downgrade(&token)))
            .is_ok()
        {
            self.finding = Some(token);
            self.status = Some("pdf-finding");
        } else {
            self.error = Some(Failure::Stopped);
        }
        cx.notify();
    }

    fn fetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let height = self.content_height(window);
        let image = self.cache.get(&self.current).map(|raster| {
            self.scale
                .display_width(self.logical_width(window), height, raster.ratio)
                * raster.ratio
        });
        let offset = self.list.logical_scroll_top().offset_in_item;
        let wanted = self.pages.request(page_range(
            self.current,
            self.count,
            height,
            f32::from(offset),
            image,
        ));
        self.cache.retain(|i, raster| {
            if !self.pages.wanted(*i) {
                raster.tiles.release(window, cx);
                cx.drop_image(raster.image.clone(), Some(window));
                false
            } else {
                true
            }
        });
        self.pending.retain(|i, _| self.pages.wanted(*i));
        for index in wanted {
            let token = Arc::new(());
            if self
                .commands
                .try_send((
                    Request::Page {
                        index,
                        target: self.target,
                    },
                    Arc::downgrade(&token),
                ))
                .is_err()
            {
                self.error = Some(Failure::Stopped);
                break;
            }
            self.pending.insert(index, token);
        }
    }
}

fn text_hint(error: Option<Failure>, text: Option<&str>) -> &'static str {
    match (error, text) {
        (Some(error), _) => error.message(),
        (_, None) => "pdf-loading",
        (_, Some(t)) if t.trim().is_empty() => "pdf-no-text",
        _ => "pdf-copy",
    }
}

impl Failure {
    fn message(self) -> &'static str {
        match self {
            Self::Missing => "pdf-missing",
            Self::TooLarge => "pdf-large",
            Self::Locked => "pdf-locked",
            Self::Damaged => "pdf-invalid",
            Self::Stopped => "pdf-stopped",
        }
    }
}

struct ReaderLayout {
    page_width: f32,
    text_width: f32,
    compact: bool,
}

impl ReaderLayout {
    fn new(width: f32, show_text: bool) -> Self {
        let text_width = if show_text {
            (width * 0.4).min(288.)
        } else {
            0.
        };
        Self {
            page_width: (width - text_width - 28.).max(100.),
            text_width,
            compact: width < 740.,
        }
    }

    fn action(&self, button: Button, key: &'static str, icon: IconName) -> Button {
        if self.compact {
            button
                .icon(icon)
                .tooltip(label(key))
                .accessibility_label(label(key))
        } else {
            button.label(label(key))
        }
    }
}

impl Reader {
    fn toolbar(&self, layout: &ReaderLayout, cx: &Context<Self>) -> Div {
        let disabled = self.error.is_some() || self.count == 0;
        h_flex()
            .flex_none()
            .px_3()
            .gap_2()
            .when(layout.compact, |row| row.px_2().gap_1())
            .h(px(50.))
            .bg(rgb(0xffffff))
            .child(
                Button::new("pdf-prev")
                    .small()
                    .outline()
                    .label("<")
                    .tooltip(label("pdf-prev"))
                    .disabled(disabled || self.current == 0)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.jump(this.current.saturating_sub(1), window, cx)
                    })),
            )
            .child(
                div().w(px(65.)).child(
                    Input::new(&self.number)
                        .small()
                        .disabled(disabled)
                        .aria_label(label("page-number")),
                ),
            )
            .child(format!("/ {}", self.count))
            .child(
                Button::new("pdf-next")
                    .small()
                    .outline()
                    .label(">")
                    .tooltip(label("pdf-next"))
                    .disabled(disabled || self.current + 1 >= self.count)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.jump(this.current + 1, window, cx)),
                    ),
            )
            .child(div().flex_1())
            .children(
                [("pdf-width", Scale::Width), ("pdf-page", Scale::Page)].map(|(key, mode)| {
                    Button::new(key)
                        .small()
                        .outline()
                        .map(|button| {
                            layout.action(
                                button,
                                key,
                                match mode {
                                    Scale::Width => IconName::ArrowLeftRight,
                                    _ => IconName::FileText,
                                },
                            )
                        })
                        .disabled(disabled)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.scale = mode;
                            this.jump(this.current, window, cx);
                        }))
                }),
            )
            .children([("-", 0.8), ("+", 1.25)].map(|(name, factor)| {
                Button::new(name)
                    .small()
                    .outline()
                    .label(name)
                    .disabled(disabled)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let width = this.logical_width(window);
                        let scale = this
                            .cache
                            .get(&this.current)
                            .map(|raster| {
                                this.scale.display_width(
                                    width,
                                    this.content_height(window),
                                    raster.ratio,
                                )
                            })
                            .unwrap_or(width)
                            * factor;
                        this.scale = Scale::Zoom(scale.clamp(200., 4096.));
                        this.jump(this.current, window, cx);
                    }))
            }))
            .child(div().flex_1())
            .when(!self.source.embedded(), |row| {
                row.child(
                    Button::new("pdf-reload")
                        .small()
                        .ghost()
                        .map(|b| layout.action(b, "pdf-reload", IconName::RotateCcw))
                        .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx))),
                )
                .child(
                    Button::new("pdf-external")
                        .small()
                        .outline()
                        .map(|b| layout.action(b, "pdf-external", IconName::ExternalLink))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Source::Local(path) = &this.source {
                                cx.open_with_system(path);
                            }
                        })),
                )
            })
    }

    fn search_bar(&self, layout: &ReaderLayout, cx: &Context<Self>) -> Div {
        h_flex()
            .flex_none()
            .gap_2()
            .px_3()
            .when(layout.compact, |row| row.px_2().gap_1())
            .h(px(46.))
            .bg(rgb(0xf9fbfb))
            .child(
                div().min_w_0().max_w(px(320.)).flex_1().child(
                    Input::new(&self.search)
                        .small()
                        .cleanable(true)
                        .aria_label(label("pdf-search")),
                ),
            )
            .child(
                Button::new("pdf-find")
                    .small()
                    .primary()
                    .map(|b| {
                        if self.finding.is_some() {
                            layout.action(b, "cancel", IconName::X)
                        } else {
                            layout.action(b, "pdf-find", IconName::Search)
                        }
                    })
                    .disabled(self.count == 0 || self.error.is_some())
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.finding.is_some() {
                            this.cancel_search(cx);
                        } else {
                            this.find(cx);
                        }
                    })),
            )
            .when_some(self.status, |row, status| row.child(label(status)))
            .when(!layout.compact, |row| row.child(div().flex_1()))
            .child(
                Button::new("pdf-copy-selection")
                    .small()
                    .outline()
                    .map(|b| layout.action(b, "copy-selection", IconName::Copy))
                    .when(!layout.compact, |b| b.tooltip(label("pdf-copy-shortcut")))
                    .disabled(!self.can_copy())
                    .on_click(cx.listener(|this, _, _, cx| this.copy_selection(cx))),
            )
            .when(!self.source.embedded(), |row| {
                row.child(
                    Button::new("pdf-text")
                        .small()
                        .outline()
                        .map(|b| {
                            layout.action(
                                b,
                                if self.show_text {
                                    "pdf-hide"
                                } else {
                                    "pdf-text"
                                },
                                IconName::FileText,
                            )
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_text = !this.show_text;
                            cx.notify();
                        })),
                )
            })
    }

    fn layout(&self, window: &Window) -> ReaderLayout {
        let width = f32::from(
            self.viewport
                .unwrap_or_else(|| window.viewport_size())
                .width,
        );
        ReaderLayout::new(width, self.show_text)
    }

    fn logical_width(&self, window: &Window) -> f32 {
        match self.scale {
            Scale::Zoom(width) => width,
            _ => self.layout(window).page_width,
        }
    }

    fn page(&self, index: usize, width: f32, height: f32, cx: &Context<Self>) -> Div {
        let row = h_flex()
            .w_full()
            .min_h(px(slot_height(height, None)))
            .justify_center()
            .py(px(6.));
        if let Some(raster) = self.cache.get(&index) {
            let width = self.scale.display_width(width, height, raster.ratio);
            let page = div()
                .relative()
                .flex_none()
                .w(px(width))
                .h(px(width * raster.ratio))
                .shadow_md()
                .child(img(raster.image.clone()).size_full())
                .child(
                    raster
                        .tiles
                        .canvas(index, raster.layer.clone(), raster.preview_size, cx),
                )
                .child(self.overlay(index, raster.layer.clone(), cx));
            row.h(px(slot_height(height, Some(width * raster.ratio))))
                .child(self.evidence_menu(page, index, cx))
        } else {
            row.h(px(slot_height(height, None)))
                .child(label("pdf-loading"))
        }
    }

    fn content_height(&self, window: &Window) -> f32 {
        let height = f32::from(
            self.viewport
                .unwrap_or_else(|| window.viewport_size())
                .height,
        );
        (height - if self.source.embedded() { 146. } else { 108. }).max(100.)
    }

    // The split pane is resized independently of its owning window. Queue
    // geometry changes after paint so we never reenter GPUI during layout.
    fn measure(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let owner = cx.weak_entity();
        let previous = self.viewport;
        gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if previous != Some(bounds.size) {
                    window.on_next_frame(move |_, cx| {
                        if let Some(view) = owner.upgrade() {
                            view.update(cx, |reader, cx| {
                                reader.viewport = Some(bounds.size);
                                cx.notify();
                            });
                        }
                    });
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }
}

impl Render for Reader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = self.layout(window);
        let width = self.logical_width(window);
        let height = self.content_height(window);
        let target = self.scale.target(width, height, window.scale_factor());
        if self.count > 0 && self.error.is_none() {
            let index = self.list.logical_scroll_top().item_ix.min(self.count - 1);
            if index != self.current {
                self.set_page(index, window, cx);
            }
            if target != self.target {
                self.target = target;
                self.clear(window, cx);
                self.list
                    .reset_with_uniform_height(self.count, px(slot_height(height, None)));
                self.list.scroll_to(ListOffset {
                    item_ix: self.current,
                    offset_in_item: px(0.),
                });
            }
            self.fetch(window, cx);
        }
        let panel = v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .items_center()
            .justify_center();
        let document = if let Some(error) = self.error {
            panel.child(label(error.message()))
        } else if self.count == 0 {
            panel.child(label("pdf-loading"))
        } else {
            let pages = list(
                self.list.clone(),
                cx.processor(move |this, index, _, cx| {
                    this.page(index, width, height, cx).into_any_element()
                }),
            )
            .w(px(width))
            .min_w_full()
            .h_full()
            .flex_none();
            panel.items_start().child(
                div()
                    .id("pdf-scroll")
                    .track_focus(&self.document_focus)
                    .capture_key_down(cx.listener(Self::document_key))
                    .size_full()
                    .overflow_x_scroll()
                    .child(pages),
            )
        };
        v_flex()
            .size_full()
            .text_size(px(14.))
            .text_color(rgb(0x243846))
            .bg(rgb(0xdce4e7))
            .relative()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(self.measure(cx))
            .child(self.toolbar(&layout, cx))
            .child(self.search_bar(&layout, cx))
            .when(self.source.embedded(), |pane| {
                pane.child(self.evidence_bar(cx))
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(document)
                    .when(self.show_text, |area| {
                        area.child(
                            v_flex()
                                .flex_none()
                                .w(px(layout.text_width))
                                .bg(rgb(0xffffff))
                                .p_3()
                                .gap_2()
                                .child(label(text_hint(
                                    self.error,
                                    self.cache.get(&self.current).map(|page| page.text.as_str()),
                                )))
                                .child(
                                    Textarea::new(&self.text)
                                        .readonly(true)
                                        .h_full()
                                        .aria_label(label("pdf-text")),
                                ),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_width_and_extracted_text_share_the_reader_pane() {
        for width in [440., 580., 1050.] {
            let layout = ReaderLayout::new(width, true);
            assert!(layout.page_width >= width / 2.);
            assert_eq!(layout.page_width + layout.text_width + 28., width);
            assert_eq!(layout.compact, width < 740.);
        }
        assert_eq!(ReaderLayout::new(1050., true).text_width, 288.);
        assert_eq!(ReaderLayout::new(440., false).page_width, 412.);
    }

    #[test]
    fn gallery_thumbnails_fit_portrait_and_landscape_without_tiles() {
        for (width, height) in [(612., 792.), (792., 612.), (800., 5000.)] {
            let size = pixel_size(width, height, THUMBNAIL);
            assert!(size.is_some_and(|(w, h)| w <= 504
                && h <= 320
                && preview_size(w, h, THUMBNAIL) == (w, h)));
        }
    }

    #[test]
    fn search_stops_on_cancel_and_rejects_a_late_hit_after_restart() {
        let original = Arc::new(());
        let token = Arc::downgrade(&original);
        let mut active = Some(original);
        let mut search = Search::new(token.clone(), "query".into(), 2, 4);
        assert!(matches!(
            search.next(),
            Some(Request::Find { start: 2, .. })
        ));
        assert!(current_search(&token, &active));
        active = Some(Arc::new(()));
        assert!(search.next().is_none());
        assert!(!current_search(&token, &active));
        assert!(!current_search(&token, &None));
    }

    #[test]
    fn search_wraps_once_and_returns_control_between_pages() {
        let active = Arc::new(());
        let mut search = Search::new(Arc::downgrade(&active), "key".into(), 2, 3);
        for expected in [2, 0, 1] {
            assert!(
                matches!(search.next(), Some(Request::Find { start, .. }) if start % 3 == expected)
            );
        }
        assert!(search.next().is_none());
    }

    #[test]
    fn distinguish_pages_without_extractable_text_from_pending_or_failed_renders() {
        assert_eq!(text_hint(None, None), "pdf-loading");
        assert_eq!(text_hint(None, Some("  \r\n")), "pdf-no-text");
        assert_eq!(text_hint(None, Some("Text")), "pdf-copy");
        assert_eq!(text_hint(Some(Failure::Locked), None), "pdf-locked");
    }

    #[test]
    fn highlight_the_original_utf8_byte_range_even_when_case_conversion_changes_length() {
        assert_eq!(matched_text("First page", "FIRST"), Some(0..5));
        assert_eq!(matched_text("\u{130} KyOto", "kyoto"), Some(3..8));
        assert_eq!(matched_text("\u{65e5}Abc", "abc"), Some(3..6));
        assert_eq!(matched_text("page", "missing"), None);
        assert_eq!(matched_text("page", ""), None);
    }

    #[test]
    fn fit_and_zoom_keep_the_final_page_and_placeholder_at_least_one_viewport_high() {
        assert_eq!(slot_height(710., None), 722.);
        assert_eq!(slot_height(710., Some(400.)), 722.);
        assert_eq!(slot_height(710., Some(890.)), 902.);
        assert_eq!(Scale::Page.display_width(1000., 600., 1.5), 400.);
        assert_eq!(Scale::Width.display_width(1000., 600., 1.5), 1000.);
    }

    #[test]
    fn closing_a_reader_cancels_pending_pixel_reservations() -> Result<(), Failure> {
        let (tx, rx) = async_channel::bounded(1);
        let (reserved, buffers) = std::sync::mpsc::channel::<PixelBuffer>();
        let reader = std::thread::spawn(move || reserve_pixels(&tx, &buffers, 4096));
        let event = rx.recv_blocking().map_err(|_| Failure::Stopped)?;
        assert!(matches!(event, ReaderEvent::Reserve(4096)));
        drop(reserved);
        assert_eq!(
            reader.join().map_err(|_| Failure::Stopped)?,
            Err(Failure::Stopped)
        );
        Ok(())
    }

    #[test]
    fn page_fit_uses_the_physical_viewport_and_includes_height_in_the_cache_key() {
        let page = Scale::Page.target(1572., 782., 1.);
        assert_eq!(pixel_size(500., 700., page), Some((559, 782)));
        assert_eq!(pixel_size(700., 200., page), Some((1572, 449)));
        assert_ne!(page, Scale::Page.target(1572., 600., 1.));
        let hidpi = Scale::Page.target(1100., 600., 1.5);
        assert_eq!(pixel_size(600., 900., hidpi), Some((600, 900)));
        for scale in [Scale::Width, Scale::Zoom(800.)] {
            let target = scale.target(800., 600., 1.5);
            assert_eq!(target, scale.target(800., 750., 1.5));
            assert_eq!(pixel_size(600., 900., target), Some((1200, 1800)));
        }
    }

    #[test]
    fn opening_and_zooming_fit_even_very_large_pages_in_the_pixel_budget() {
        let target = Scale::Width.target(900., 800., 1.);
        assert_eq!(pixel_size(600., 800., target), Some((900, 1200)));
        assert_eq!(pixel_size(0., 800., target), None);
        assert_eq!(pixel_size(f32::INFINITY, 800., target), None);
        assert_eq!(pixel_size(1., f32::NAN, target), None);
        assert!(
            pixel_size(60., 9_000., Scale::Width.target(4_000., 800., 1.))
                .is_some_and(|(w, h)| w * h <= MAX_PIXELS)
        );
    }

    #[test]
    fn shrink_the_fallback_for_wide_and_high_zoom_pages() -> Result<(), &'static str> {
        let zoom = Scale::Zoom(4096.).target(4096., 780., 1.);
        let (w, h) = pixel_size(600., 800., zoom).ok_or("invalid size")?;
        assert_eq!(preview_size(w, h, zoom), (w.div_ceil(2), h.div_ceil(2)));
        let width = Scale::Width.target(1572., 780., 1.);
        assert_eq!(preview_size(1572, 2096, width), (786, 1048));
        let small = Scale::Width.target(1200., 780., 1.);
        assert_eq!(preview_size(1200, 2000, small), (1200, 2000));
        assert_eq!(preview_size(1200, 2001, small), (600, 1001));
        let page = Scale::Page.target(2800., 2048., 1.);
        assert_eq!(preview_size(1536, 2048, page), (1536, 2048));
        assert_eq!(preview_size(1, 4096, zoom), (1, 4096));
        Ok(())
    }

    #[test]
    fn prefetch_only_as_the_next_page_approaches_the_viewport() {
        assert_eq!(page_range(3, 6, 780., 0., None), 3..4);
        assert_eq!(page_range(3, 6, 780., 0., Some(780.)), 3..5);
        assert_eq!(page_range(3, 6, 780., 0., Some(5373.)), 3..4);
        assert_eq!(page_range(3, 6, 780., 3900., Some(5373.)), 3..5);
        assert_eq!(page_range(5, 6, 780., 0., Some(780.)), 5..6);
    }

    #[test]
    fn reading_position_and_pages_are_bounded() {
        assert_eq!(page_index("1", 3), Some(0));
        assert_eq!(page_index("3", 3), Some(2));
        for bad in ["0", "-1", "4", "bad", ""] {
            assert_eq!(page_index(bad, 3), None);
        }
    }

    #[test]
    fn navigation_prioritizes_visible_pages_and_evicts_obsolete_images() {
        let mut pages = Pages::default();
        assert_eq!(pages.request(3..6), [3, 4, 5]);
        assert!(pages.request(4..6).is_empty());
        assert_eq!(pages.request(40..42), [40, 41]);
        assert!(!pages.wanted(3));
    }
}
