//! Device-pixel coverage for high zoom, independent of the page preview.
use gpui::{Bounds, Context, Pixels, RenderImage, Window, canvas, point, prelude::*, px, size};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

use super::{Failure, Reader, Request, selection::Layer};

const EDGE: u32 = 1000;
const MAX_AXIS: u32 = 32768;
const MAX_TILES: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(super) struct Tile {
    pub page_width: u32,
    pub page_height: u32,
    pub x: u32,
    pub y: u32,
}

impl Tile {
    // Validate both untrusted worker replies and requests before any allocation.
    pub(super) fn size(self) -> Option<(u32, u32)> {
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

    fn bounds(self, page: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        let (w, h) = self.size()?;
        let sx = f32::from(page.size.width) / self.page_width as f32;
        let sy = f32::from(page.size.height) / self.page_height as f32;
        Some(Bounds::new(
            page.origin + point(px(self.x as f32 * sx), px(self.y as f32 * sy)),
            size(px(w as f32 * sx), px(h as f32 * sy)),
        ))
    }
}

fn visible(
    page: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    scale: f32,
    preview: (u32, u32),
) -> Vec<Tile> {
    let area = page.intersect(&clip);
    let (w, h) = (f32::from(area.size.width), f32::from(area.size.height));
    if w <= 0. || h <= 0. {
        return Vec::new();
    }
    let (pw, ph) = (f32::from(page.size.width), f32::from(page.size.height));
    // Keep 1:1 pixels through a 4K viewport, even for a much larger page.
    // On larger displays bound the cache to at most five by four tiles.
    let density = scale
        .min(4000. / w.max(h))
        .min(3000. / w.min(h))
        .min(MAX_AXIS as f32 / pw.max(ph));
    let page_width = (pw * density).round() as u32;
    let page_height = (ph * density).round() as u32;
    if page_width <= preview.0.saturating_add(1) && page_height <= preview.1.saturating_add(1) {
        return Vec::new();
    }
    let range = |start: Pixels, end: Pixels, extent: f32, pixels: u32| {
        let map = |offset: Pixels| f32::from(offset) / extent * pixels as f32;
        let first = map(start).floor() as u32 / EDGE;
        let last = (map(end).ceil() as u32).min(pixels).div_ceil(EDGE);
        first..last
    };
    let xs = range(
        area.left() - page.left(),
        area.right() - page.left(),
        pw,
        page_width,
    );
    let ys = range(
        area.top() - page.top(),
        area.bottom() - page.top(),
        ph,
        page_height,
    );
    ys.flat_map(|y| {
        xs.clone().map(move |x| Tile {
            page_width,
            page_height,
            x: x * EDGE,
            y: y * EDGE,
        })
    })
    .take(MAX_TILES)
    .collect()
}

enum State {
    Pending { _token: Arc<()> },
    Ready(Arc<RenderImage>),
}

#[derive(Default)]
pub(super) struct Tiles(BTreeMap<Tile, State>);

impl Tiles {
    pub(super) fn discard(self, cx: &mut gpui::App) {
        for state in self.0.into_values() {
            if let State::Ready(image) = state {
                cx.drop_image(image, None);
            }
        }
    }

    pub(super) fn release(&mut self, window: &mut Window, cx: &mut Context<Reader>) {
        self.retain(&[], window, cx);
    }

    fn retain(&mut self, wanted: &[Tile], window: &mut Window, cx: &mut Context<Reader>) {
        self.0.retain(|tile, state| {
            if wanted.contains(tile) {
                return true;
            }
            if let State::Ready(image) = state {
                cx.drop_image(image.clone(), Some(window));
            }
            // Dropping a pending token cancels the decoder's queued command.
            false
        });
    }

    pub(super) fn complete(&mut self, tile: Tile, pixels: Vec<u8>) -> Result<bool, Failure> {
        let Some(state @ State::Pending { .. }) = self.0.get_mut(&tile) else {
            return Ok(false);
        };
        let (w, h) = tile.size().ok_or(Failure::Damaged)?;
        let data = image::RgbaImage::from_raw(w, h, pixels).ok_or(Failure::Damaged)?;
        *state = State::Ready(Arc::new(RenderImage::new([image::Frame::new(data)])));
        Ok(true)
    }

    pub(super) fn canvas(
        &self,
        index: usize,
        layer: Arc<Layer>,
        preview_size: (u32, u32),
        cx: &Context<Reader>,
    ) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        let snapshot: Vec<_> = self
            .0
            .iter()
            .map(|(tile, state)| {
                (
                    *tile,
                    match state {
                        State::Ready(image) => Some(image.clone()),
                        State::Pending { .. } => None,
                    },
                )
            })
            .collect();
        canvas(
            |_, _, _| (),
            move |page, _, window, _| {
                let wanted = visible(
                    page,
                    window.content_mask().bounds,
                    window.scale_factor(),
                    preview_size,
                );
                for (tile, image) in &snapshot {
                    if wanted.contains(tile)
                        && let Some(image) = image
                        && let Some(bounds) = tile.bounds(page)
                    {
                        // Keep the complete preview underneath if the GPU cannot
                        // upload an optional detail tile.
                        let _ = window.paint_image(
                            bounds,
                            bounds,
                            Default::default(),
                            image.clone(),
                            0,
                            false,
                        );
                    }
                }
                if wanted.len() != snapshot.len()
                    || snapshot.iter().any(|(tile, _)| !wanted.contains(tile))
                {
                    // Use the actual scrolled viewport, and update only after paint.
                    window.on_next_frame(move |window, cx| {
                        // Closing the reading window cancels the pending update.
                        let _ = view.update(cx, |reader, cx| {
                            reader.request_tiles(index, &layer, wanted, window, cx);
                        });
                    });
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }
}

impl Reader {
    fn request_tiles(
        &mut self,
        index: usize,
        layer: &Arc<Layer>,
        wanted: Vec<Tile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.cache.get_mut(&index) else {
            return;
        };
        if !Arc::ptr_eq(layer, &page.layer) || self.error.is_some() {
            return;
        }
        page.tiles.retain(&wanted, window, cx);
        cx.notify();
        for tile in wanted {
            if let std::collections::btree_map::Entry::Vacant(slot) = page.tiles.0.entry(tile) {
                let token = Arc::new(());
                if self
                    .commands
                    .try_send((Request::Tile { index, tile }, Arc::downgrade(&token)))
                    .is_err()
                {
                    self.error = Some(Failure::Stopped);
                    cx.notify();
                    break;
                }
                slot.insert(State::Pending { _token: token });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};
    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn validate_edge_tiles_before_allocating_and_ignore_cancelled_replies() -> Result<(), Failure> {
        let tile = Tile {
            page_width: 2017,
            page_height: 4033,
            x: 2000,
            y: 4000,
        };
        assert_eq!(tile.size(), Some((17, 33)));
        assert_eq!(Tile { x: 3000, ..tile }.size(), None);
        assert_eq!(Tile { y: 4001, ..tile }.size(), None);
        assert_eq!(
            Tile {
                page_height: u32::MAX,
                ..tile
            }
            .size(),
            None
        );
        assert_eq!(
            Tile {
                page_width: 0,
                ..tile
            }
            .size(),
            None
        );
        let mut cache = Tiles::default();
        assert!(!cache.complete(tile, Vec::new())?);
        cache.0.insert(
            tile,
            State::Pending {
                _token: Arc::new(()),
            },
        );
        assert_eq!(cache.complete(tile, vec![0; 4]), Err(Failure::Damaged));
        assert!(cache.complete(tile, vec![0; 17 * 33 * 4])?);
        assert!(!cache.complete(tile, vec![0; 17 * 33 * 4])?);
        Ok(())
    }

    #[test]
    fn high_dpi_zoom_rerenders_only_the_visible_physical_pixels() {
        let page = rect(-550., -1020., 4096., 6144.);
        let clip = rect(0., 0., 900., 600.);
        let tiles = visible(page, clip, 2., (1633, 2449));
        assert_eq!(tiles.len(), 4);
        assert!(tiles.contains(&Tile {
            page_width: 8192,
            page_height: 12288,
            x: 1000,
            y: 2000
        }));
        assert!(tiles.contains(&Tile {
            page_width: 8192,
            page_height: 12288,
            x: 2000,
            y: 3000
        }));
        assert!(tiles.iter().all(|t| t.x >= EDGE && t.y >= 2 * EDGE));
        assert_eq!(
            tiles,
            visible(rect(-551., -1021., 4096., 6144.), clip, 2., (1633, 2449))
        );
        assert_ne!(
            tiles,
            visible(rect(-2551., -2021., 4096., 6144.), clip, 2., (1633, 2449))
        );
    }

    #[test]
    fn avoids_full_page_allocations_and_unneeded_overlays() {
        let page = rect(-249., -230., 4096., 6144.);
        assert!(visible(page, rect(5000., 0., 1024., 1024.), 1., (1200, 1800)).is_empty());
        assert!(visible(page, page, 1., (4096, 6144)).is_empty());
        let display = rect(0., 0., 3840., 2160.);
        let sharp = visible(page, display, 1., (1633, 2449));
        assert!(sharp.iter().any(|t| t.page_width == 4096 && t.x == 4000));
        for scale in [1., 1.25, 1.5, 2., 4., 32.] {
            let tiles = visible(page, display, scale, (1633, 2449));
            assert!((1..=20).contains(&tiles.len()));
        }
    }
}
