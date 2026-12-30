//! Keep the horizontal and vertical scroll axes independent.
use super::{ACCENT, LINE, MUTED};
use crate::ui::theme::rgb;
use crate::ui::{LibraryView, label};
use gpui::{
    AnyElement, Bounds, Context, CursorStyle, HitboxBehavior, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Orientation, Role, ScrollEvent, Window, canvas, div, fill, point,
    prelude::*, px, size,
};
use gpui_kit::component::v_flex;

impl LibraryView {
    pub(crate) fn grid_scroller(
        &self,
        list: AnyElement,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let width = self.layout.grid_width();
        v_flex()
            .id("table-scroll")
            .track_focus(&self.list_focus)
            .focus(|s| s.border_color(rgb(ACCENT)))
            .border_1()
            .border_color(rgb(LINE))
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(
                v_flex()
                    .id("table-viewport")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    // A horizontal overflow scroller maps vertical wheel events
                    // to X as a fallback. Clip instead and drive only this handle.
                    .overflow_hidden()
                    .track_scroll(&self.results.horizontal.handle)
                    .child(
                        v_flex()
                            .min_w(px(width))
                            .w_full()
                            .h_full()
                            .child(self.grid_header(cx))
                            .child(list),
                    ),
            )
            .child(self.horizontal_bar(cx))
            .child(self.grid_gestures(cx))
    }

    fn grid_gestures(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        // Capture before the virtual list can convert an X-only delta to Y.
        let scroll = cx.listener(|this, event: &ScrollEvent, _, cx| {
            if this.layout.resizing_column().is_some() {
                cx.stop_propagation();
                return;
            }
            crate::ui::backups::activity();
            let delta = event
                .delta
                .pixel_delta(px(f32::from(this.prefs.app.row_height)));
            if this
                .results
                .horizontal
                .scroll(delta.x, delta.y, event.shift)
            {
                cx.stop_propagation();
                cx.notify();
            }
        });
        let drag = cx.listener(|this, event: &MouseMoveEvent, _, cx| {
            if this.layout.resizing_column().is_some() {
                if !event.dragging() {
                    this.release_column(None, cx);
                } else if this.layout.drag_column_to(f32::from(event.position.x)) {
                    cx.notify();
                }
            } else if this.results.horizontal.dragging() {
                if event.dragging() {
                    this.results.horizontal.drag(event.position.x);
                } else {
                    // Mouse-up may have happened outside the OS window.
                    this.results.horizontal.release();
                }
                cx.notify();
            }
        });
        let resizing = self.layout.resizing_column().is_some();
        let release = cx.listener(|this, event: &MouseUpEvent, _, cx| {
            if event.button == MouseButton::Left && this.layout.resizing_column().is_some() {
                this.release_column(Some(f32::from(event.position.x)), cx);
            }
        });
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                if resizing {
                    window.set_window_cursor_style(CursorStyle::ResizeColumn);
                }
                // Capture release across the window even before the first redraw.
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase.capture() {
                        release(event, window, cx);
                    }
                });
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase.capture() && hitbox.should_handle_scroll(window) {
                        scroll(event, window, cx);
                    }
                });
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase.capture() {
                        drag(event, window, cx);
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    fn finish_pan(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.button == MouseButton::Left && self.results.horizontal.dragging() {
            self.results.horizontal.drag(event.position.x);
            self.results.horizontal.release();
            cx.notify();
        }
    }

    fn horizontal_bar(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let scroll = self.results.horizontal.clone();
        let dragging = scroll.dragging();
        div()
            .id("table-scrollbar")
            .role(Role::ScrollBar)
            .aria_orientation(Orientation::Horizontal)
            .aria_label(label("table-horizontal"))
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(scroll.handle.max_offset().x.to_f64())
            .aria_numeric_value(-scroll.handle.offset().x.to_f64())
            .w_full()
            .h(px(16.))
            .flex_shrink_0()
            .bg(rgb(0xeaf0f3))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(LINE)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.results.horizontal.press(event.position.x);
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .capture_any_mouse_up(cx.listener(Self::finish_pan))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_pan))
            // Paint from this frame's viewport after GPUI clamps the scroll
            // offset. Never size the thumb from the previous frame's layout.
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let bar = scroll.bar();
                        let thumb = Bounds::new(
                            bounds.origin + point(px(bar.left), px(3.)),
                            size(px(bar.width), px(10.)),
                        );
                        let color = if scroll.handle.max_offset().x == px(0.) {
                            LINE
                        } else if dragging {
                            ACCENT
                        } else {
                            MUTED
                        };
                        let mut shape = fill(thumb, rgb(color));
                        shape.corner_radii = px(5.).into();
                        window.paint_quad(shape);
                    },
                )
                .size_full(),
            )
    }
}
