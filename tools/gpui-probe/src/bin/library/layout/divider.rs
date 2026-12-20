//! A divider occupies its own flex slot. During a drag, listen on the
//! window so crossing an editor or scrolling table cannot lose the pointer.
use gpui::{
    Context, CursorStyle, Div, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Orientation, Pixels, Role, Window, canvas, div, prelude::*, px, rgb,
};

use super::{DIVIDER, MIN_RIGHT};
use crate::{LibraryView, label, view::ACCENT};

impl LibraryView {
    fn pane_limit(&self, window: &Window) -> u16 {
        self.layout.right_limit(
            f32::from(window.viewport_size().width),
            !Self::narrow(window),
        )
    }

    pub(crate) fn right_width(&self, window: &Window) -> Pixels {
        px(f32::from(self.layout.fitted_right(self.pane_limit(window))))
    }

    pub(crate) fn step_right(&mut self, wider: bool, window: &Window) {
        let limit = self.pane_limit(window);
        let current = self.layout.fitted_right(limit);
        if wider && current < limit {
            self.layout.right = current.saturating_add(12).min(limit);
        } else if !wider && current > MIN_RIGHT {
            self.layout.right = (current - 12).max(MIN_RIGHT);
        }
    }

    pub(crate) fn divider(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        div()
            .id("right-pane-divider")
            .role(Role::Splitter)
            .aria_orientation(Orientation::Vertical)
            .aria_label(label("resize-panel"))
            .w(px(DIVIDER))
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_col_resize()
            .hover(|style| style.bg(rgb(0xc0dedb)))
            .when(self.layout.drag.is_some(), |style| style.bg(rgb(0xc0dedb)))
            .child(div().w(px(2.)).h(px(48.)).rounded_full().bg(rgb(ACCENT)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    let limit = this.pane_limit(window);
                    this.layout.start_resize(f32::from(event.position.x), limit);
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }

    fn release_resize(&mut self, pointer: Option<f32>, window: &Window, cx: &mut Context<Self>) {
        let limit = self.pane_limit(window);
        if self.layout.finish_resize(pointer, limit).is_err() {
            self.results.notice = Some("action-failed");
        }
        cx.notify();
    }

    fn resize_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout.drag.is_some() && event.button == MouseButton::Left {
            self.release_resize(Some(f32::from(event.position.x)), window, cx);
        }
    }

    pub(crate) fn track_resize(&self, root: Div, cx: &Context<Self>) -> Div {
        // Capture release even if the input arrives before the next paint.
        let root = root
            .capture_any_mouse_up(cx.listener(Self::resize_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::resize_up));
        if self.layout.drag.is_none() {
            return root;
        }
        let update = cx.listener(|this, event: &MouseMoveEvent, window, cx| {
            if this.layout.drag.is_none() {
                return;
            }
            if !event.dragging() {
                // A platform may omit mouse-up outside the OS window. Commit
                // the last drag sample, ignoring the re-entry position.
                this.release_resize(None, window, cx);
            } else if this
                .layout
                .drag_to(f32::from(event.position.x), this.pane_limit(window))
            {
                cx.notify();
            }
        });
        root.child(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    window.set_window_cursor_style(CursorStyle::ResizeColumn);
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase.capture() {
                            update(event, window, cx);
                        }
                    });
                },
            )
            .absolute()
            .size_0(),
        )
    }
}
