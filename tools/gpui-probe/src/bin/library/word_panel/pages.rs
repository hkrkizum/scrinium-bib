//! The primary preview is a WordCraft page. Keep only one raster and let the worker own
//! WordCraft's document, fonts and layout.

pub(super) mod flow;
use super::{
    Panel, Preview, label,
    zoom::{Zoom, anchor, horizontal},
};
use crate::{theme::rgb, view::ERROR, word_pages::Page};
use gpui::{
    Bounds, Context, Div, Pixels, RenderImage, ScrollHandle, div, img, point, prelude::*, px,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::Scrollbar,
    v_flex,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

struct Request(Arc<AtomicBool>);

impl Drop for Request {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

struct Raster {
    image: Arc<RenderImage>,
    reduced: Vec<(u32, Arc<RenderImage>)>,
    count: usize,
    aspect: f32,
    width: f32,
}

impl Raster {
    fn decode(mut page: Page) -> Result<Self, &'static str> {
        if page.count == 0
            || !(1.0..=1_000_000.0).contains(&page.points)
            || page.width == 0
            || page.height == 0
            || u64::from(page.width) * u64::from(page.height) != (page.rgba.len() / 4) as u64
            || !page.rgba.len().is_multiple_of(4)
        {
            return Err(label("page-error"));
        }
        // WordCraft paints on opaque paper. GPUI expects BGRA rather than RGBA.
        for pixel in page.rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let data = image::RgbaImage::from_raw(page.width, page.height, page.rgba)
            .ok_or_else(|| label("page-error"))?;
        // GPUI samples the nearest few source pixels. On a narrow screen
        // that skips entire strokes. Average 2x2 blocks in the background;
        // the extra levels together cost at most a third of this one page.
        let mut levels = Vec::new();
        let mut source = &data;
        while source.width() >= 384 && source.height() >= 2 {
            levels.push(image::imageops::thumbnail(
                source,
                source.width() / 2,
                source.height() / 2,
            ));
            source = levels.last().ok_or_else(|| label("page-error"))?;
        }
        let image = |data| Arc::new(RenderImage::new([image::Frame::new(data)]));
        Ok(Self {
            image: image(data),
            reduced: levels
                .into_iter()
                .map(|data| (data.width(), image(data)))
                .collect(),
            count: page.count,
            width: page.points * 96. / 72.,
            aspect: page.width as f32 / page.height as f32,
        })
    }

    fn for_display(&self, width: f32, device_scale: f32) -> &Arc<RenderImage> {
        let pixels = width * device_scale;
        self.reduced
            .iter()
            .rev()
            .find(|(w, _)| *w as f32 >= pixels)
            .map_or(&self.image, |(_, image)| image)
    }
}

/// State retained by the parent so the page number survives tab changes.
#[derive(Default)]
pub(super) struct Pages {
    index: usize,
    zoom: Zoom,
    viewport: [f32; 2],
    device_scale: f32,
    scroll: ScrollHandle,
    preview: Option<Arc<Preview>>,
    pending: Option<Request>,
    result: Option<Result<Raster, &'static str>>,
}

impl Pages {
    /// Activate this tab or replace the formatted snapshot after a save.
    pub(super) fn show(&mut self, preview: Arc<Preview>, cx: &mut Context<Panel>) {
        if self
            .preview
            .as_ref()
            .is_some_and(|p| Arc::ptr_eq(p, &preview))
        {
            return;
        }
        self.preview = Some(preview);
        self.load(cx);
    }

    /// Leaving the tab releases the bitmap and cancels any worker.
    pub(super) fn stop(&mut self) {
        self.pending = None;
        self.result = None;
        self.preview = None;
    }

    fn start(&mut self) -> Arc<AtomicBool> {
        // Keep the existing sheet visible during a background refresh.
        let cancel = Arc::new(AtomicBool::new(false));
        self.pending = Some(Request(cancel.clone()));
        cancel
    }

    fn accept(&mut self, ticket: &Arc<AtomicBool>, result: Result<Raster, &'static str>) -> bool {
        if !self
            .pending
            .as_ref()
            .is_some_and(|pending| Arc::ptr_eq(ticket, &pending.0))
        {
            return false;
        }
        self.pending = None;
        if let Ok(raster) = &result {
            self.index = self.index.min(raster.count - 1);
        }
        self.result = Some(result);
        true
    }

    fn load(&mut self, cx: &mut Context<Panel>) {
        let Some(preview) = self.preview.clone() else {
            return;
        };
        let index = self.index;
        let ticket = self.start();
        let cancel = ticket.clone();
        let work = cx.background_spawn(async move {
            preview
                .book()?
                .page_at(index, &cancel, false)
                .map_err(|_| label("page-error"))
                .and_then(Raster::decode)
        });
        cx.spawn(async move |panel, cx| {
            let result = work.await;
            // The window may have closed while the worker was exiting.
            let _ = panel.update(cx, |panel, cx| {
                if panel.pages.accept(&ticket, result) {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn step(&self, delta: isize) -> Option<usize> {
        let count = self.result.as_ref()?.as_ref().ok()?.count;
        self.index
            .checked_add_signed(delta)
            .filter(|index| *index < count)
    }

    fn raster(&self) -> Option<&Raster> {
        self.result.as_ref()?.as_ref().ok()
    }

    pub(super) fn selected(&self, mode: Zoom) -> bool {
        self.zoom == mode
    }

    pub(super) fn loading(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn navigation(&self, cx: &Context<Panel>) -> Div {
        let row = h_flex().flex_shrink_0().gap_1();
        let Some(raster) = self.raster() else {
            return row;
        };
        let turn = |key: &'static str, icon: IconName, delta| {
            Button::new(key)
                .small()
                .ghost()
                .icon(icon)
                .tooltip(label(key))
                .disabled(self.loading() || self.step(delta).is_none())
                .on_click(cx.listener(move |panel, _, _, cx| {
                    if let Some(index) = panel.pages.step(delta) {
                        panel.pages.index = index;
                        panel.pages.scroll.set_offset(Default::default());
                        panel.pages.result = None;
                        panel.pages.load(cx);
                    }
                }))
        };
        row.child(turn("page-prev", IconName::ChevronLeft, -1))
            .child(format!("{} / {}", self.index + 1, raster.count))
            .child(turn("page-next", IconName::ChevronRight, 1))
    }

    fn sheet(&self) -> [f32; 2] {
        self.raster()
            .map_or([816., 1056.], |r| [r.width, r.width / r.aspect])
    }

    fn available(&self) -> [f32; 2] {
        self.viewport.map(|side| (side - 20.).max(1.))
    }

    pub(super) fn percent(&self) -> u16 {
        (self.zoom.scale(self.available(), self.sheet()) * 100.)
            .round()
            .max(1.) as u16
    }

    pub(super) fn zoom_to(&mut self, next: Zoom) {
        let sheet = self.sheet();
        let view = self.available();
        let before = self.zoom.scale(view, sheet);
        let after = next.scale(view, sheet);
        let offset = self.scroll.offset();
        let x = horizontal(
            sheet[0] * before,
            sheet[0] * after,
            view[0],
            offset.x.into(),
        );
        let y = anchor(
            sheet[1] * before,
            sheet[1] * after,
            view[1],
            offset.y.into(),
        );
        self.scroll.set_offset(point(px(x), px(y)));
        self.zoom = next;
    }

    /// Use the actual viewport after panels, fonts and window decorations take
    /// their space. Fit modes track a resize; a manual scale remains absolute.
    fn paper(&self, raster: &Raster, cx: &Context<Panel>) -> Div {
        let sheet = self.sheet();
        let factor = self.zoom.scale(self.available(), sheet);
        let page = div()
            .flex_none()
            .w(px(sheet[0] * factor))
            .h(px(sheet[1] * factor))
            .shadow_md()
            .child(
                img(raster
                    .for_display(sheet[0] * factor, self.device_scale)
                    .clone())
                .size_full(),
            );
        let scroll = v_flex()
            .size_full()
            .p(px(10.))
            .when(sheet[0] * factor <= self.available()[0] + 0.1, |body| {
                body.items_center()
            })
            .id("word-page-scroll")
            .overflow_scroll()
            .track_scroll(&self.scroll)
            .child(page);
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(0xe5e9ee))
            .child(scroll)
            .on_children_prepainted(cx.processor(
                |panel, bounds: Vec<Bounds<Pixels>>, window, cx| {
                    let Some(rect) = bounds.first() else {
                        return;
                    };
                    let size = [f32::from(rect.size.width), f32::from(rect.size.height)];
                    let scale = window.scale_factor();
                    if size != panel.pages.viewport || scale != panel.pages.device_scale {
                        panel.pages.device_scale = scale;
                        panel.pages.viewport = size;
                        cx.on_next_frame(window, |_, _, cx| cx.notify());
                    }
                },
            ))
            .child(Scrollbar::new(&self.scroll).viewport_from_layout())
    }
    /// Zoom changes the display size, never the snapshot or export resolution.
    pub(super) fn view(&self, cx: &Context<Panel>) -> Div {
        let panel = v_flex().flex_1().w_full().min_h_0().min_w_0().gap_2();
        match &self.result {
            None => panel
                .items_center()
                .justify_center()
                .child(label("page-loading")),
            Some(Err(error)) => panel
                .items_center()
                .justify_center()
                .child(div().text_color(rgb(ERROR)).child(*error))
                .child(
                    Button::new("page-retry")
                        .small()
                        .outline()
                        .label(label("page-retry"))
                        .on_click(cx.listener(|panel, _, _, cx| panel.pages.load(cx))),
                ),
            Some(Ok(raster)) => self.paper(raster, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(count: usize) -> Page {
        Page {
            count,
            map: Default::default(),
            width: 1,
            points: 612.,
            height: 1,
            rgba: vec![255, 64, 2, 255],
        }
    }

    #[test]
    fn page_is_bgra_and_incomplete_pixels_are_rejected() -> Result<(), &'static str> {
        let result = Raster::decode(page(1))?;
        assert_eq!(result.image.as_bytes(0), Some([2, 64, 255, 255].as_slice()));
        let mut bad = page(1);
        bad.rgba.clear();
        assert!(Raster::decode(bad).is_err());
        assert!(Raster::decode(page(0)).is_err());
        Ok(())
    }

    #[test]
    fn reduced_pages_keep_thin_strokes_and_hidpi_uses_the_full_image() -> Result<(), &'static str> {
        let mut stripes = page(1);
        stripes.width = 512;
        stripes.height = 32;
        stripes.rgba = [0, 0, 0, 255, 255, 255, 255, 255].repeat(512 * 16);
        let raster = Raster::decode(stripes)?;
        let reduced = raster.for_display(240., 1.);
        let data = reduced.as_bytes(0).ok_or("missing filtered image")?;
        assert_eq!(data.len(), 256 * 16 * 4);
        assert!(
            data.as_chunks::<4>()
                .0
                .iter()
                .all(|p| (127..=128).contains(&p[0]) && p[3] == 255)
        );
        assert!(Arc::ptr_eq(raster.for_display(240., 2.), &raster.image));
        assert!(Arc::ptr_eq(raster.for_display(900., 1.), &raster.image));
        Ok(())
    }

    #[test]
    fn a_newer_snapshot_wins_and_shrinking_drafts_keep_the_last_available_page() {
        let mut pages = Pages {
            index: 7,
            ..Default::default()
        };
        let old = pages.start();
        let current = pages.start();
        assert!(old.load(Ordering::Acquire));
        assert!(!pages.accept(&old, Raster::decode(page(1))));
        assert_eq!(pages.index, 7);
        assert!(pages.accept(&current, Raster::decode(page(3))));
        assert_eq!(pages.index, 2);
        assert_eq!(pages.step(1), None);
        assert_eq!(pages.step(-1), Some(1));
        let pending = pages.start();
        assert!(pages.loading());
        assert!(pages.raster().is_some());
        pages.stop();
        assert!(!pages.loading());
        assert!(pending.load(Ordering::Acquire));
        assert!(!pages.accept(&pending, Err("stale")));
        assert!(pages.result.is_none());
        let closing = pages.start();
        drop(pages);
        assert!(closing.load(Ordering::Acquire));
    }
}
