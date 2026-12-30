//! Geometry from the same layout as the raster. No independent text shaping.
use super::{Pages, Panel, Proof, hits};
use crate::services::word_pages::map::Sheet;
use gpui::{
    Bounds, ClipboardItem, Context, CursorStyle, DispatchPhase, HitboxBehavior, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Window, canvas, fill, point,
    prelude::*, px, rgba, size,
};
use std::ops::Range;

#[derive(Clone, Copy)]
pub(super) struct Selection {
    page: usize,
    from: usize,
    to: usize,
    dragging: bool,
}

fn hit(sheet: &Sheet, frame: Bounds<Pixels>, p: Point<Pixels>) -> Option<usize> {
    let local = p - frame.origin;
    hits::at(
        sheet,
        f32::from(local.x) * sheet.width / f32::from(frame.size.width),
        f32::from(local.y) * sheet.height / f32::from(frame.size.height),
    )
}

impl Panel {
    pub(in crate::ui::word_panel) fn resolve_destination(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pages.opening {
            return;
        }
        let Some((paragraph, range)) = self.pages.destination.take() else {
            return;
        };
        if !self.pages.reveal(paragraph, range.as_ref()) {
            self.go_to_body(paragraph, window, cx);
        }
    }
}

impl Pages {
    pub(in crate::ui::word_panel) fn seek(
        &mut self,
        paragraph: usize,
        range: Option<Range<usize>>,
    ) {
        self.selection = None;
        self.destination = Some((paragraph, range));
    }

    fn reveal(&mut self, paragraph: usize, range: Option<&Range<usize>>) -> bool {
        let Some(proof) = self.proof.as_ref() else {
            return false;
        };
        let Some((n, run)) = hits::locate(&proof.map, &proof.aligned, paragraph, range) else {
            return false;
        };
        let sheet = &proof.map.pages[n];
        let cell = proof.strip.cells[n];
        let left = cell.left + run.x * cell.width / sheet.width;
        let top = cell.top + run.y * cell.height / sheet.height;
        let offset = self.scroll.offset();
        let shift = |start: f32, length: f32, view: f32, offset: Pixels| {
            let x = start + f32::from(offset);
            if x < 0. || x + length > view {
                px((view * 0.24 - start).min(0.))
            } else {
                offset
            }
        };
        let x = shift(
            left,
            run.w * cell.width / sheet.width,
            self.viewport[0],
            offset.x,
        );
        let y = shift(
            top,
            run.h * cell.height / sheet.height,
            self.viewport[1],
            offset.y,
        );
        self.scroll.set_offset(point(x, y));
        self.index = n;
        self.pin = Some((n, -f32::from(y)));
        true
    }

    pub(super) fn copy(&self, cx: &mut Context<Panel>) -> bool {
        if !self.opening
            && let Some(s) = self.selection
            && let Some(proof) = &self.proof
            && let Some(text) = hits::copy(&proof.map, s.page, s.from, s.to)
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            return true;
        }
        false
    }

    pub(super) fn overlay(
        &self,
        n: usize,
        proof: &Proof,
        active: Option<&(usize, Range<usize>)>,
        cx: &Context<Panel>,
    ) -> impl IntoElement + use<> {
        let sheet = &proof.map.pages[n];
        let selection = self.selection.filter(|s| s.page == n);
        let body = self
            .preview
            .as_ref()
            .and_then(|p| p.reading.as_ref())
            .map(|d| &d.body);
        let mut marks = Vec::new();
        for (i, run) in sheet.runs.iter().enumerate() {
            let para = proof.aligned.get(run.paragraph).copied().flatten();
            let selected =
                selection.is_some_and(|s| (s.from.min(s.to)..=s.from.max(s.to)).contains(&i));
            let found = active
                .is_some_and(|(p, r)| Some(*p) == para && r.start < run.end && r.end > run.start);
            let span = body.and_then(|b| b.paragraphs.get(para?)).and_then(|line| {
                let j = line.spans.partition_point(|s| s.range.end <= run.start);
                line.spans
                    .get(j)
                    .filter(|s| s.range.start <= run.start && s.range.end >= run.end)
            });
            let color = if selected {
                0x2786f05c
            } else if found {
                0xffc10770
            } else if span.is_some_and(|s| s.error) {
                0xed37424c
            } else if span.is_some_and(|s| s.site.is_some()) {
                0x1564aa1f
            } else {
                continue;
            };
            marks.push((*run, color));
        }
        let map = proof.map.clone();
        let down = cx.listener(move |this, &(frame, pos), window, cx| {
            if !this.session.current
                || this.pages.opening
                || !this
                    .pages
                    .proof
                    .as_ref()
                    .is_some_and(|p| std::sync::Arc::ptr_eq(&p.map, &map))
            {
                return;
            }
            window.blur(cx);
            this.pages.selection = hit(&map.pages[n], frame, pos).map(|from| Selection {
                page: n,
                from,
                to: from,
                dragging: true,
            });
            cx.notify();
        });
        let map = proof.map.clone();
        let drag = cx.listener(
            move |this, &(frame, pos, release): &(Bounds<Pixels>, Point<Pixels>, bool), _, cx| {
                let pages = &mut this.pages;
                let Some(s) = &mut pages.selection else {
                    return;
                };
                if !s.dragging || s.page != n || pages.opening || !this.session.current {
                    return;
                }
                let Some(proof) = &pages.proof else { return };
                if !std::sync::Arc::ptr_eq(&proof.map, &map) {
                    return;
                }
                let sheet = &map.pages[n];
                let under = hit(sheet, frame, pos);
                if let Some(i) = under
                    && s.to != i
                {
                    s.to = i;
                    cx.notify();
                }
                if release {
                    s.dragging = false;
                    if s.from == s.to
                        && under == Some(s.from)
                        && let Some(data) = pages.preview.as_ref().and_then(|p| p.reading.as_ref())
                        && let Some(site) =
                            hits::site(&sheet.runs[s.from], &proof.aligned, &data.body)
                    {
                        pages.selection = None;
                        this.pick_site(site, cx);
                    }
                }
            },
        );
        let drag = std::rc::Rc::new(drag);
        let (width, height) = (sheet.width, sheet.height);
        canvas(
            |frame, window, _| window.insert_hitbox(frame, HitboxBehavior::Normal),
            move |frame, hitbox, window, _| {
                let sx = f32::from(frame.size.width) / width;
                let sy = f32::from(frame.size.height) / height;
                window.set_cursor_style(CursorStyle::IBeam, &hitbox);
                for (r, color) in marks {
                    let rect = Bounds::new(
                        frame.origin + point(px(r.x * sx), px(r.y * sy)),
                        size(px(r.w * sx), px(r.h * sy)),
                    );
                    window.paint_quad(fill(rect, rgba(color)));
                }
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble
                        && e.button == MouseButton::Left
                        && hitbox.is_hovered(window)
                    {
                        down(&(frame, e.position), window, cx);
                    }
                });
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
        .left_0()
        .top_0()
        .size_full()
    }
}
