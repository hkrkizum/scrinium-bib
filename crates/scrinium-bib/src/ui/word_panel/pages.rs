//! A continuous virtual strip of immutable WordCraft pages.

mod budget;
mod cache;
use crate::services::operations::documents::history;
mod hits;
mod navigation;
mod overlay;
use self::cache::Proof;
use gpui::{App, Window};
pub(super) mod flow;
use super::{
    Panel, Preview, label,
    zoom::{Zoom, horizontal},
};
use crate::ui::{
    theme::{ERROR, rgb},
    word_pages::Page,
};
use gpui::{
    Bounds, Context, Div, Pixels, RenderImage, ScrollHandle, div, img, point, prelude::*, px,
};

use gpui_kit::component::{Sizable as _, button::Button, scroll::Scrollbar, v_flex};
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

impl Raster {
    fn release(self, mut window: Option<&mut Window>, cx: &mut App) {
        for (_, small) in self.reduced {
            cx.drop_image(small, window.as_deref_mut());
        }
        cx.drop_image(self.image, window);
    }
}

#[derive(Default)]
pub(super) struct Pages {
    index: usize,
    zoom: Zoom,
    viewport: [f32; 2],
    device_scale: f32,
    scroll: ScrollHandle,
    preview: Option<Arc<Preview>>,
    ticket: Option<Request>,
    opening: bool,
    proof: Option<Proof>,
    error: Option<&'static str>,
    saved: (usize, f32),
    pin: Option<(usize, f32)>,
    selection: Option<overlay::Selection>,
    destination: Option<(usize, Option<std::ops::Range<usize>>)>,
}

impl Pages {
    pub(super) fn restore(&mut self, saved: history::Saved) {
        self.saved = (saved.page, saved.fraction);
        self.index = saved.page;
        self.zoom = saved.zoom;
    }

    pub(super) fn remember(&self, text_scale: u16) -> history::Saved {
        let (page, fraction) = self.position();
        history::Saved {
            page,
            fraction,
            zoom: self.zoom,
            text_scale,
        }
    }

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

    pub(super) fn stop(&mut self, cx: &mut App) {
        self.saved = self.position();
        self.pin = None;
        self.ticket = None;
        self.opening = false;
        self.error = None;
        self.preview = None;
        self.selection = None;
        self.destination = None;
        if let Some(old) = self.proof.take() {
            old.release(cx);
        }
    }

    // A save makes both the initial render and background page fetches
    // obsolete immediately. Retain the visible rasters during the debounce.
    fn retire(&mut self) -> Option<Arc<crate::services::word_pages::Book>> {
        self.ticket = None;
        self.opening = false;
        self.preview = None;
        self.selection = None;
        self.proof.as_mut().and_then(|proof| proof.book.take())
    }

    pub(super) fn supersede(&mut self, cx: &mut App) {
        if let Some(book) = self.retire() {
            cx.background_spawn(async move { drop(book) }).detach();
        }
    }

    fn start(&mut self) -> Arc<AtomicBool> {
        self.error = None;
        self.destination = None;
        self.selection = None;
        self.opening = true;
        let cancel = Arc::new(AtomicBool::new(false));
        self.ticket = Some(Request(cancel.clone()));
        cancel
    }

    fn is_current(&self, ticket: &Arc<AtomicBool>) -> bool {
        self.ticket
            .as_ref()
            .is_some_and(|p| Arc::ptr_eq(ticket, &p.0))
    }

    fn load(&mut self, cx: &mut Context<Panel>) {
        let Some(preview) = self.preview.clone() else {
            return;
        };
        let ticket = self.start();
        let cancel = ticket.clone();
        let index = self.index;
        let compact = self.percent() as f32 * self.device_scale <= 112.5;
        // Reap the preceding worker off the UI thread, before starting its
        // replacement. The previous paper can stay visible in the meantime.
        let old = self.proof.as_mut().and_then(|proof| proof.book.take());
        let work = cx.background_spawn(async move {
            drop(old);
            if cancel.load(Ordering::Acquire) {
                return Err(label("page-error"));
            }
            let book = Arc::new(preview.book().map_err(|error| error.label())?);
            let page = book
                .page_at(index, &cancel, compact)
                .map_err(|_| label("page-error"))?;
            let map = page.map.clone();
            if cancel.load(Ordering::Acquire) || map.pages.len() != page.count || page.count == 0 {
                return Err(label("page-error"));
            }
            let aligned = preview
                .reading
                .as_ref()
                .map_or_else(Vec::new, |r| map.align(&r.body.paragraphs));
            let sizes = map
                .pages
                .iter()
                .map(|s| [s.width * 96. / 72., s.height * 96. / 72.])
                .collect();
            if cancel.load(Ordering::Acquire) {
                return Err(label("page-error"));
            }
            let n = index.min(page.count - 1);
            let cache =
                std::collections::HashMap::from([(n, (compact, 3072, Raster::decode(page)?))]);
            Ok(Proof {
                book: Some(book),
                map,
                aligned,
                sizes,
                cache,
                strip: Default::default(),
                failed: Default::default(),
                fetching: false,
            })
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            // A finished proof may still own a child process. Never wait on
            // that worker from the UI thread after a save or window close.
            if ticket.load(Ordering::Acquire) {
                cx.background_executor()
                    .spawn(async move { drop(result) })
                    .detach();
                return;
            }
            // A closed window has no pending presentation.
            let _ = view.update(cx, |panel, cx| {
                let pages = &mut panel.pages;
                if !pages.is_current(&ticket) {
                    return;
                }
                pages.opening = false;
                pages.saved = pages.position();
                if let Some(old) = pages.proof.take() {
                    old.release(cx);
                }
                match result {
                    Err(error) => pages.error = Some(error),
                    Ok(proof) => {
                        pages.proof = Some(proof);
                        if pages.viewport[0] == 0. {
                            pages.viewport = [680., 730.];
                            pages.device_scale = 1.;
                        }
                        pages.layout(pages.saved);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn offset(&self) -> f32 {
        -f32::from(self.scroll.offset().y)
    }

    fn position(&self) -> (usize, f32) {
        if let Some((n, _)) = self.pin
            && n == self.index
            && let Some(p) = &self.proof
            && p.strip.restore((n, 0.)) >= self.offset() - 0.1
        {
            return (n, 0.);
        }
        self.proof
            .as_ref()
            .map_or(self.saved, |p| p.strip.position(self.offset()))
    }

    fn layout(&mut self, position: (usize, f32)) {
        let view = self.available()[0];
        let Some(proof) = &mut self.proof else { return };
        let old = proof.strip.cells.get(self.index).copied();
        proof.strip = flow::Strip::new(&proof.sizes, self.viewport, self.zoom);
        let y = proof.strip.restore(position);
        self.index = position.0.min(proof.sizes.len() - 1);
        if self.pin.is_some() || (position.1 == 0. && position.0 > 0) {
            self.pin = Some((self.index, y));
        }
        let cell = proof.strip.cells[self.index];
        let x = Self::align_x(
            old.unwrap_or(cell),
            cell,
            view,
            self.scroll.offset().x.into(),
        );
        self.scroll.set_offset(point(px(x), px(-y)));
    }

    // A landscape section can make the strip much wider than the current
    // sheet. Anchor in sheet coordinates, then translate back to the strip.
    fn align_x(old: flow::Cell, cell: flow::Cell, view: f32, x: f32) -> f32 {
        let local = x + old.left - flow::PAD;
        let offset = if cell.width < view {
            (view - cell.width) * 0.5
        } else {
            horizontal(old.width, cell.width, view, local)
        };
        offset - (cell.left - flow::PAD)
    }

    fn count(&self) -> usize {
        self.proof.as_ref().map_or(0, |p| p.sizes.len())
    }

    fn step(&self, delta: isize) -> Option<usize> {
        self.index
            .checked_add_signed(delta)
            .filter(|i| *i < self.count())
    }

    fn jump(&mut self, index: usize, cx: &mut Context<Panel>) {
        if let Some(p) = &self.proof
            && index < p.sizes.len()
        {
            let y = p.strip.restore((index, 0.));
            let x = Self::align_x(
                p.strip.cells[self.index],
                p.strip.cells[index],
                self.available()[0],
                self.scroll.offset().x.into(),
            );
            self.index = index;
            self.pin = Some((index, y));
            self.scroll.set_offset(point(px(x), px(-y)));
            cx.notify();
        }
    }

    pub(super) fn selected(&self, mode: Zoom) -> bool {
        self.zoom == mode
    }
    pub(super) fn loading(&self) -> bool {
        self.opening
    }

    fn sheet(&self) -> [f32; 2] {
        self.proof
            .as_ref()
            .and_then(|p| p.sizes.get(self.index))
            .copied()
            .unwrap_or([816., 1056.])
    }

    fn available(&self) -> [f32; 2] {
        self.viewport.map(|side| (side - 2. * flow::PAD).max(1.))
    }

    pub(super) fn percent(&self) -> u16 {
        (flow::scale(self.zoom, self.available(), self.sheet()) * 100.)
            .round()
            .max(1.) as u16
    }

    pub(super) fn zoom_to(&mut self, next: Zoom) {
        self.zoom = next;
        self.layout(self.position());
    }

    fn retry(&self, cx: &Context<Panel>) -> Div {
        v_flex()
            .size_full()
            .justify_center()
            .items_center()
            .child(
                div()
                    .text_color(rgb(ERROR))
                    .child(self.error.unwrap_or_else(|| label("page-error"))),
            )
            .child(
                Button::new("page-retry")
                    .small()
                    .outline()
                    .label(label("page-retry"))
                    .on_click(cx.listener(|panel, _, _, cx| panel.pages.load(cx))),
            )
    }

    fn paper(
        &self,
        proof: &Proof,
        active: Option<(usize, std::ops::Range<usize>)>,
        cx: &Context<Panel>,
    ) -> Div {
        let strip = &proof.strip;
        let y = self.offset();
        let visible = strip.visible(y, self.viewport[1]);
        let paper = div()
            .relative()
            .flex_none()
            .w(px(strip.width))
            .h(px(strip.height))
            .children(visible.map(|n| {
                let cell = strip.cells[n];
                let page = div()
                    .absolute()
                    .left(px(cell.left))
                    .top(px(cell.top))
                    .w(px(cell.width))
                    .h(px(cell.height))
                    .shadow_md()
                    .bg(rgb(0xffffff));
                if let Some((_, _, raster)) = proof.cache.get(&n) {
                    page.child(
                        img(raster.for_display(cell.width, self.device_scale).clone()).size_full(),
                    )
                    .when(!self.opening, |page| {
                        page.child(self.overlay(n, proof, active.as_ref(), cx))
                    })
                } else if proof.failed.contains(&n) {
                    page.child(self.retry(cx))
                } else {
                    page.flex()
                        .justify_center()
                        .items_center()
                        .child(label("page-loading"))
                }
            }));
        let scroll = v_flex()
            .size_full()
            .id("word-page-scroll")
            .overflow_scroll()
            .track_scroll(&self.scroll)
            .child(paper);
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(0xe5e9ee))
            .child(scroll)
            .on_children_prepainted(cx.processor(
                move |panel, bounds: Vec<Bounds<Pixels>>, window, cx| {
                    let Some(rect) = bounds.first() else { return };
                    let size = [f32::from(rect.size.width), f32::from(rect.size.height)];
                    let scale = window.scale_factor();
                    let pages = &mut panel.pages;
                    if size != pages.viewport || scale != pages.device_scale {
                        pages.device_scale = scale;
                        pages.viewport = size;
                        pages.layout(pages.position());
                        cx.on_next_frame(window, |_, _, cx| cx.notify());
                    } else if (pages.offset() - y).abs() > 0.1 {
                        cx.on_next_frame(window, |_, _, cx| cx.notify());
                    }
                },
            ))
            .child(Scrollbar::new(&self.scroll).viewport_from_layout())
    }

    pub(super) fn view(
        &self,
        active: Option<(usize, std::ops::Range<usize>)>,
        cx: &Context<Panel>,
    ) -> Div {
        match &self.proof {
            Some(proof) => self.paper(proof, active, cx),
            None if self.error.is_some() => self.retry(cx),
            None => v_flex()
                .size_full()
                .justify_center()
                .items_center()
                .child(label("page-loading")),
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
    fn save_cancels_a_worker_before_its_replacement_exists() {
        let mut pages = Pages::default();
        let first = pages.start();
        assert!(pages.loading());
        assert!(pages.retire().is_none());
        assert!(first.load(Ordering::Acquire));
        assert!(!pages.is_current(&first));
        assert!(!pages.loading());
        let second = pages.start();
        assert!(!second.load(Ordering::Acquire));
        assert!(!pages.is_current(&first));
    }

    #[test]
    fn only_the_current_snapshot_can_publish_pages() {
        let mut pages = Pages::default();
        let old = pages.start();
        let new = pages.start();
        assert!(old.load(Ordering::Acquire));
        assert!(pages.loading());
        assert!(!pages.is_current(&old));
        assert!(pages.is_current(&new));
        drop(pages);
        assert!(new.load(Ordering::Acquire));
    }

    #[test]
    fn zoom_keeps_the_active_page_visible_beside_wider_sections() -> Result<(), &'static str> {
        let mut pages = Pages {
            viewport: [420., 750.],
            proof: Some(Proof {
                book: None,
                map: Default::default(),
                aligned: vec![],
                sizes: vec![[800., 1000.], [2000., 1000.]],
                strip: Default::default(),
                cache: Default::default(),
                failed: Default::default(),
                fetching: false,
            }),
            ..Default::default()
        };
        pages.layout((0, 0.));
        let left = |pages: &Pages| -> Result<f32, &'static str> {
            let strip = &pages.proof.as_ref().ok_or("missing paper")?.strip;
            Ok(strip.cells[0].left + f32::from(pages.scroll.offset().x))
        };
        assert_eq!(left(&pages)?, 10.);
        pages.zoom_to(Zoom::Percent(100));
        assert_eq!(left(&pages)?, -70.);
        pages.zoom_to(Zoom::Percent(150));
        assert_eq!(left(&pages)?, -110.);
        pages.zoom_to(Zoom::Percent(25));
        assert_eq!(left(&pages)?, 110.);
        pages.zoom_to(Zoom::Width);
        assert_eq!(left(&pages)?, 10.);
        Ok(())
    }
}
