//! Page-local PDF text in reading order. Coordinates refer to the raster,
//! never the window or a particular zoom level.

use std::sync::Arc;

use gpui::{
    Bounds, Context, CursorStyle, DispatchPhase, HitboxBehavior, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Window, canvas, fill, point,
    prelude::*, px, rgba, size,
};
pub(super) use reference_pdf::Glyph;

use super::Reader;
use std::ops::Range;

/// A manual page reference or an exact selection on one physical page.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Capture {
    /// One-based physical page, independent of the printed page number.
    pub(crate) page: usize,
    /// Half-open offsets in raw Unicode scalars, never UTF-8 bytes.
    pub(crate) range: Option<Range<usize>>,
    /// Original quote including line breaks and ligatures.
    pub(crate) text: String,
    /// Left, top, right, bottom in the rotated crop, normalized to [0, 1].
    pub(crate) bounds: Option<[f32; 4]>,
}

impl Capture {
    pub(super) fn page(index: usize) -> Self {
        Self {
            page: index + 1,
            range: None,
            text: String::new(),
            bounds: None,
        }
    }
}

pub(super) struct Layer {
    pub width: u32,
    pub height: u32,
    pub glyphs: Vec<Glyph>,
}

#[derive(Clone, Copy)]
pub(super) struct Selection {
    page: usize,
    anchor: usize,
    origin: Point<Pixels>,
    end: Option<usize>,
    dragging: bool,
}

impl Layer {
    // Use the exact painted bounds, including any list and horizontal scroll.
    fn closest(&self, frame: Bounds<Pixels>, position: Point<Pixels>) -> Option<(usize, f32)> {
        let scale_x = f32::from(frame.size.width) / self.width as f32;
        let scale_y = f32::from(frame.size.height) / self.height as f32;
        let x = f32::from(position.x - frame.origin.x);
        let y = f32::from(position.y - frame.origin.y);
        let mut best = None;
        let mut distance = f32::INFINITY;
        for (index, Glyph(_, [left, top, right, bottom])) in self.glyphs.iter().copied().enumerate()
        {
            if left >= right || top >= bottom {
                continue;
            }
            let dx = (left as f32 * scale_x - x)
                .max(x - right as f32 * scale_x)
                .max(0.);
            let dy = (top as f32 * scale_y - y)
                .max(y - bottom as f32 * scale_y)
                .max(0.);
            let d = dx * dx + dy * dy;
            if d < distance {
                best = Some((index, d));
                distance = d;
                if distance == 0. {
                    break;
                }
            }
        }
        best
    }

    fn begin(
        &self,
        page: usize,
        frame: Bounds<Pixels>,
        origin: Point<Pixels>,
    ) -> Option<Selection> {
        let (anchor, distance) = self.closest(frame, origin)?;
        // Tolerate a few pixels of leading whitespace, but ignore page margins.
        (distance <= 36.).then_some(Selection {
            page,
            anchor,
            origin,
            end: None,
            dragging: true,
        })
    }
}

impl Selection {
    pub(super) fn completed_page(self) -> Option<usize> {
        self.end.map(|_| self.page)
    }

    // Search returns UTF-8 byte offsets, while the paper overlay uses glyph indices.
    pub(super) fn from_match(page: usize, text: &str, range: &Range<usize>) -> Option<Self> {
        let anchor = text.get(..range.start)?.chars().count();
        let length = text.get(range.clone())?.chars().count();
        Self::from_range(page, anchor..anchor + length)
    }

    pub(super) fn from_range(page: usize, range: Range<usize>) -> Option<Self> {
        if range.is_empty() || range.end > reference_pdf::MAX_CHARS {
            return None;
        }
        Some(Self {
            page,
            anchor: range.start,
            end: Some(range.end - 1),
            origin: Point::default(),
            dragging: false,
        })
    }

    fn extend(
        &mut self,
        layer: &Layer,
        frame: Bounds<Pixels>,
        position: Point<Pixels>,
        release: bool,
    ) {
        if !self.dragging {
            return;
        }
        self.dragging = !release;
        if self.end.is_none() && (position - self.origin).magnitude() < 2. {
            return;
        }
        self.end = layer.closest(frame, position).map(|(index, _)| index);
    }

    fn selected<'a>(&self, page: usize, layer: &'a Layer) -> Option<&'a [Glyph]> {
        let end = self.end?;
        if page != self.page {
            return None;
        }
        layer
            .glyphs
            .get(self.anchor.min(end)..=self.anchor.max(end))
    }

    fn text(&self, page: usize, layer: &Layer) -> Option<String> {
        let glyphs = self.selected(page, layer)?;
        Some(glyphs.iter().map(|glyph| glyph.0).collect())
    }

    pub(super) fn capture(&self, page: usize, layer: &Layer) -> Option<Capture> {
        let end = self.end?;
        let selected = self.selected(page, layer)?;
        let text: String = selected.iter().map(|g| g.0).collect();
        if text.trim().is_empty() || text.contains('\u{c}') {
            return None;
        }
        // Ignore generated separators. Their zero rectangles must not drag
        // multi-line evidence to the top-left corner of the page.
        let [x1, y1, x2, y2] = selected
            .iter()
            .map(|glyph| glyph.1)
            .filter(|[x1, y1, x2, y2]| x1 < x2 && y1 < y2)
            .reduce(|[l, t, r, b], [x, y, w, h]| [l.min(x), t.min(y), r.max(w), b.max(h)])?;
        let (w, h) = (layer.width as f32, layer.height as f32);
        Some(Capture {
            page: page + 1,
            text,
            range: Some(self.anchor.min(end)..self.anchor.max(end) + 1),
            bounds: Some([
                f32::from(x1) / w,
                f32::from(y1) / h,
                f32::from(x2) / w,
                f32::from(y2) / h,
            ]),
        })
    }

    fn highlights(&self, page: usize, layer: &Layer, frame: Bounds<Pixels>) -> Vec<Bounds<Pixels>> {
        let mut rows: Vec<Bounds<Pixels>> = Vec::new();
        let sx = f32::from(frame.size.width) / layer.width as f32;
        let sy = f32::from(frame.size.height) / layer.height as f32;
        for Glyph(_, [left, top, right, bottom]) in self
            .selected(page, layer)
            .unwrap_or_default()
            .iter()
            .copied()
        {
            if left >= right || top >= bottom {
                continue;
            }
            let rect = Bounds::new(
                frame.origin + point(px(left as f32 * sx), px(top as f32 * sy)),
                size(
                    px((right - left) as f32 * sx),
                    px((bottom - top) as f32 * sy),
                ),
            );
            // Merge adjacent cells on the same line to avoid double alpha.
            if let Some(last) = rows.last_mut()
                && (last.top() - rect.top()).abs() <= px(1.)
                && (last.bottom() - rect.bottom()).abs() <= px(1.)
                && rect.left() <= last.right() + px(2.)
                && last.left() <= rect.right() + px(2.)
            {
                *last = last.union(&rect);
            } else {
                rows.push(rect);
            }
        }
        rows
    }
}

impl Reader {
    pub(super) fn can_copy(&self) -> bool {
        self.error.is_none()
            && self
                .selection
                .is_some_and(|s| s.end.is_some() && self.cache.contains_key(&s.page))
    }

    pub(super) fn copy_selection(&self, cx: &mut Context<Self>) {
        if self.error.is_none()
            && let Some(selection) = self.selection
            && let Some(page) = self.cache.get(&selection.page)
            && let Some(text) = selection.text(selection.page, &page.layer)
        {
            crate::ui::style_clipboard::plain(text.replace('\u{c}', "\n"), cx);
        }
    }

    pub(super) fn document_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        let modifiers = key.modifiers;
        if !self.document_focus.is_focused(window) || event.prefer_character_input {
            return;
        }
        if key.key == "c"
            && modifiers.secondary(cx)
            && !modifiers.shift
            && !modifiers.alt
            && self.can_copy()
        {
            self.copy_selection(cx);
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    pub(super) fn overlay(
        &self,
        page: usize,
        layer: Arc<Layer>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let selection = self.selection.filter(|s| s.page == page);
        let hit = self.search_hit.filter(|s| s.page == page);
        let down = cx.listener(move |this, &(frame, pos), window, cx| {
            this.document_focus.focus(window, cx);
            this.selection = this
                .cache
                .get(&page)
                .and_then(|p| p.layer.begin(page, frame, pos));
            cx.notify();
        });
        let drag = cx.listener(move |this, &(frame, pos, release), _, cx| {
            if let Some(drag) = &mut this.selection
                && drag.page == page
                && drag.dragging
                && let Some(raster) = this.cache.get(&page)
            {
                let end = drag.end;
                drag.extend(&raster.layer, frame, pos, release);
                if drag.end != end {
                    cx.notify();
                }
            }
        });
        let drag = std::rc::Rc::new(drag);
        canvas(
            |frame, window, _| window.insert_hitbox(frame, HitboxBehavior::Normal),
            move |frame, hitbox, window, _| {
                if !layer.glyphs.is_empty() {
                    window.set_cursor_style(CursorStyle::IBeam, &hitbox);
                }
                if let Some(selection) = selection {
                    for rect in selection.highlights(page, &layer, frame) {
                        window.paint_quad(fill(rect, rgba(0x2786f05c)));
                    }
                } else if let Some(hit) = hit {
                    for rect in hit.highlights(page, &layer, frame) {
                        window.paint_quad(fill(rect, rgba(0xffc10770)));
                    }
                }
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble
                        && e.button == MouseButton::Left
                        && hitbox.is_hovered(window)
                    {
                        down(&(frame, e.position), window, cx);
                    }
                });
                // Keep tracking the anchor page if the pointer leaves its bounds.
                let extend = drag.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && e.dragging() {
                        extend(&(frame, e.position, false), window, cx);
                    }
                });
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                        drag(&(frame, e.position, true), window, cx);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    fn sheet() -> Layer {
        Layer {
            width: 400,
            height: 600,
            glyphs: vec![
                Glyph('A', [100, 20, 120, 60]),
                Glyph('\u{65e5}', [120, 20, 160, 60]),
                Glyph(' ', [160, 20, 180, 60]),
                Glyph('B', [180, 20, 200, 60]),
                Glyph('\r', [0; 4]),
                Glyph('\n', [0; 4]),
                Glyph('C', [100, 80, 120, 120]),
            ],
        }
    }

    #[test]
    fn search_highlights_follow_original_glyphs_across_lines() -> Result<(), &'static str> {
        let layer = sheet();
        let text = "A\u{65e5} B\r\nC";
        let range = reference_pdf::matched_text(text, "b c").ok_or("No match")?;
        let hit = Selection::from_match(2, text, &range).ok_or("No hit")?;
        let frame = Bounds::new(point(px(-40.), px(123.)), size(px(200.), px(300.)));
        assert_eq!(hit.text(2, &layer).as_deref(), Some("B\r\nC"));
        assert!(!hit.dragging);
        assert_eq!(
            hit.highlights(2, &layer, frame),
            [
                Bounds::new(point(px(50.), px(133.)), size(px(10.), px(20.))),
                Bounds::new(point(px(10.), px(163.)), size(px(10.), px(20.))),
            ]
        );
        assert!(hit.highlights(3, &layer, frame).is_empty());
        assert!(Selection::from_match(2, text, &(2..3)).is_none());
        assert!(Selection::from_match(2, text, &(4..4)).is_none());
        Ok(())
    }

    #[test]
    fn highlighting_and_hit_testing_share_the_zoomed_scrolled_page_bounds()
    -> Result<(), &'static str> {
        let layer = sheet();
        let frame = Bounds::new(point(px(-40.), px(123.)), size(px(200.), px(300.)));
        let start = point(px(29.), px(142.));
        let end = point(px(55.), px(140.));
        let mut drag = layer.begin(2, frame, start).ok_or("Missing glyph")?;
        assert_eq!(drag.text(2, &layer), None);
        drag.extend(&layer, frame, end, false);
        assert_eq!(drag.text(2, &layer).as_deref(), Some("\u{65e5} B"));
        assert_eq!(drag.text(1, &layer), None);
        assert_eq!(
            drag.highlights(2, &layer, frame),
            [Bounds::new(
                point(px(20.), px(133.)),
                size(px(40.), px(20.))
            )]
        );
        assert!(drag.highlights(1, &layer, frame).is_empty());
        assert!(layer.begin(2, frame, point(px(10.), px(210.))).is_none());
        Ok(())
    }

    #[test]
    fn reverse_drag_preserves_line_breaks_and_stops_on_release() -> Result<(), &'static str> {
        let layer = sheet();
        let frame = Bounds::new(point(px(0.), px(0.)), size(px(800.), px(1200.)));
        let mut drag = layer
            .begin(0, frame, point(px(225.), px(211.)))
            .ok_or("Missing glyph")?;
        drag.extend(&layer, frame, point(px(276.), px(78.)), true);
        drag.extend(&layer, frame, point(px(202.), px(80.)), false);
        assert_eq!(drag.text(0, &layer).as_deref(), Some("\u{65e5} B\r\nC"));
        assert_eq!(drag.highlights(0, &layer, frame).len(), 2);
        Ok(())
    }

    #[test]
    fn evidence_uses_one_based_pages_and_scalar_ranges_for_reopened_hits()
    -> Result<(), &'static str> {
        let layer = sheet();
        let hit = Selection::from_range(4, 1..7).ok_or("hit")?;
        let item = hit.capture(4, &layer).ok_or("capture")?;
        assert_eq!(item.page, 5);
        assert_eq!(item.text, "\u{65e5} B\r\nC");
        assert_eq!(item.range, Some(1..7));
        assert_eq!(item.bounds, Some([0.25, 20. / 600., 0.5, 0.2]));
        assert!(hit.capture(3, &layer).is_none());
        assert!(Selection::from_range(0, 1..1).is_none());
        assert!(
            Selection::from_range(0, 0..8)
                .and_then(|hit| hit.capture(0, &layer))
                .is_none()
        );
        assert!(
            Selection::from_range(0, 4..6)
                .and_then(|hit| hit.capture(0, &layer))
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn reverse_drag_captures_the_same_original_quote_as_a_restored_range()
    -> Result<(), &'static str> {
        let layer = sheet();
        let frame = Bounds::new(point(px(0.), px(0.)), size(px(800.), px(1200.)));
        let mut drag = layer
            .begin(0, frame, point(px(225.), px(211.)))
            .ok_or("anchor")?;
        drag.extend(&layer, frame, point(px(276.), px(78.)), true);
        let saved = drag.capture(0, &layer).ok_or("drag")?;
        assert_eq!(saved.range, Some(1..7));
        let hit = Selection::from_range(0, 1..7).ok_or("hit")?;
        assert_eq!(saved, hit.capture(0, &layer).ok_or("restored")?);
        let manual = Capture::page(0);
        assert_eq!(manual.page, 1);
        assert!(manual.range.is_none() && manual.bounds.is_none() && manual.text.is_empty());
        Ok(())
    }
}
