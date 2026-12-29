//! Page proofs are opt-in. Keep only one raster and let the worker own
//! WordCraft's document, fonts and layout.

use super::{Panel, Preview, label};
use crate::{theme::rgb, view::ERROR, word_pages::Page};
use gpui::{Context, Div, RenderImage, ScrollHandle, div, img, prelude::*, relative};
use gpui_kit::component::{
    Disableable as _, Sizable as _, button::Button, h_flex, scroll::Scrollbar, v_flex,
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
    count: usize,
    aspect: f32,
}

impl Raster {
    fn decode(mut page: Page) -> Result<Self, &'static str> {
        if page.count == 0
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
        Ok(Self {
            image: Arc::new(RenderImage::new([image::Frame::new(data)])),
            count: page.count,
            aspect: page.width as f32 / page.height as f32,
        })
    }
}

/// State retained by the parent so the page number survives tab changes.
#[derive(Default)]
pub(super) struct Pages {
    index: usize,
    zoom: i32,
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
        self.result = None;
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
        let work = cx
            .background_spawn(async move { preview.page(index, &cancel).and_then(Raster::decode) });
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

    fn controls(&self, raster: &Raster, cx: &Context<Panel>) -> Div {
        let turn = |key: &'static str, delta| {
            Button::new(key)
                .small()
                .outline()
                .label(label(key))
                .disabled(self.step(delta).is_none())
                .on_click(cx.listener(move |panel, _, _, cx| {
                    if let Some(index) = panel.pages.step(delta) {
                        panel.pages.index = index;
                        panel.pages.scroll.set_offset(Default::default());
                        panel.pages.load(cx);
                    }
                }))
        };
        let resize = |key: &'static str, target: i32| {
            Button::new(key)
                .small()
                .outline()
                .label(label(key))
                .disabled(!(-2..=4).contains(&target) || self.zoom == target)
                .on_click(cx.listener(move |panel, _, _, cx| {
                    panel.pages.zoom = target;
                    cx.notify();
                }))
        };
        h_flex()
            .gap_2()
            .flex_wrap()
            .flex_none()
            .w_full()
            .child(turn("page-prev", -1))
            .child(format!("{} / {}", self.index + 1, raster.count))
            .child(turn("page-next", 1))
            .child(div().flex_1())
            .child(resize("page-smaller", self.zoom - 1))
            .child(format!("{}%", self.percent()))
            .child(resize("page-larger", self.zoom + 1))
            .child(resize("page-width", 0))
    }

    fn percent(&self) -> i32 {
        100 + self.zoom * 25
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
            Some(Ok(raster)) => {
                let page = div()
                    .flex_none()
                    .w(relative(self.percent() as f32 / 100.))
                    .aspect_ratio(raster.aspect)
                    .shadow_md()
                    .child(img(raster.image.clone()).size_full());
                let scroll = v_flex()
                    .size_full()
                    .p_3()
                    .when(self.zoom < 0, |body| body.items_center())
                    .id("word-page-scroll")
                    .overflow_scroll()
                    .track_scroll(&self.scroll)
                    .child(page);
                panel.child(self.controls(raster, cx)).child(
                    div()
                        .relative()
                        .flex_1()
                        .w_full()
                        .min_h_0()
                        .overflow_hidden()
                        .bg(rgb(0xeaf0f3))
                        .child(scroll)
                        .child(Scrollbar::new(&self.scroll).viewport_from_layout()),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(count: usize) -> Page {
        Page {
            count,
            width: 1,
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
        pages.stop();
        assert!(pending.load(Ordering::Acquire));
        assert!(!pages.accept(&pending, Err("stale")));
        assert!(pages.result.is_none());
        let closing = pages.start();
        drop(pages);
        assert!(closing.load(Ordering::Acquire));
    }
}
