//! A divider occupies its own flex slot. During a drag, listen on the
//! window so crossing an editor or scrolling table cannot lose the pointer.
use crate::ui::theme::rgb;
use gpui::{
    Context, CursorStyle, Div, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Orientation, Role, Window, canvas, div, prelude::*, px,
};

use super::{DIVIDER, Panes, Side};
use crate::ui::{LibraryView, label, theme::ACCENT};
use gpui_kit::{
    assets::IconName,
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
    },
};

impl LibraryView {
    fn panes(&self, window: &Window) -> Panes {
        self.layout.panes(
            f32::from(self.available_width(window)),
            self.narrow(window),
            self.show_editor,
            self.query.in_trash(),
        )
    }

    pub(crate) fn list_visible(&self, window: &Window) -> bool {
        !self.panes(window).replaces_list
    }

    pub(crate) fn sidebar_visible(&self, window: &Window) -> bool {
        self.panes(window).sidebar
    }

    pub(crate) fn inspector_visible(&self, window: &Window) -> bool {
        self.panes(window).inspector
    }

    pub(crate) fn pane_width(&self, side: Side, window: &Window) -> u16 {
        self.panes(window).width(side)
    }

    pub(crate) fn step_pane(&mut self, side: Side, wider: bool, window: &Window) {
        let panes = self.panes(window);
        let current = panes.width(side);
        let next = if wider {
            current.saturating_add(12)
        } else {
            current.saturating_sub(12)
        };
        let next = panes.clamp(side, next);
        if next != current {
            self.layout.set_width(side, next);
        }
    }

    fn set_pane(&mut self, side: Side, collapsed: bool, cx: &mut Context<Self>) {
        if self.layout.set_collapsed(side, collapsed).is_err() {
            self.results.notice = Some("action-failed");
        }
        cx.notify();
    }

    pub(crate) fn reveal_inspector(&mut self, cx: &mut Context<Self>) {
        self.show_editor = true;
        self.set_pane(Side::Right, false, cx);
    }

    pub(crate) fn reveal_sidebar(&mut self, cx: &mut Context<Self>) {
        self.show_editor = false;
        self.set_pane(Side::Left, false, cx);
    }

    pub(crate) fn pane_toggle(&self, side: Side, window: &Window, cx: &Context<Self>) -> Button {
        let visible = match side {
            Side::Left => self.sidebar_visible(window),
            Side::Right => self.inspector_visible(window),
        };
        let (key, icon) = match (side, visible) {
            (Side::Left, true) => ("collapse-sidebar", IconName::PanelLeftClose),
            (Side::Left, false) => ("expand-sidebar", IconName::PanelLeftOpen),
            (Side::Right, true) => ("collapse-inspector", IconName::PanelRightClose),
            (Side::Right, false) => ("expand-inspector", IconName::PanelRightOpen),
        };
        Button::new(key)
            .small()
            .ghost()
            .icon(icon)
            .aria_expanded(visible)
            .tooltip(label(key))
            .accessibility_label(label(key))
            .on_click(cx.listener(move |this, _, window, cx| {
                if !visible {
                    this.show_editor = side == Side::Right;
                }
                this.set_pane(side, visible, cx);
                // Hidden controls must not keep receiving text or keyboard shortcuts.
                this.list_focus.focus(window, cx);
            }))
    }

    pub(crate) fn divider(&self, side: Side, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (id, key) = match side {
            Side::Left => ("left-pane-divider", "resize-sidebar"),
            Side::Right => ("right-pane-divider", "resize-panel"),
        };
        div()
            .id(id)
            .role(Role::Splitter)
            .aria_orientation(Orientation::Vertical)
            .aria_label(label(key))
            .w(px(f32::from(DIVIDER)))
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_col_resize()
            .hover(|style| style.bg(rgb(crate::ui::theme::HANDLE)))
            .when(
                self.layout.drag.as_ref().is_some_and(|d| d.side == side),
                |style| style.bg(rgb(crate::ui::theme::HANDLE)),
            )
            .child(div().w(px(2.)).h(px(48.)).rounded_full().bg(rgb(ACCENT)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    let panes = this.panes(window);
                    this.layout
                        .start_resize(side, f32::from(event.position.x), panes);
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }

    fn release_resize(&mut self, pointer: Option<f32>, window: &Window, cx: &mut Context<Self>) {
        let panes = self.panes(window);
        if self.layout.finish_resize(pointer, panes).is_err() {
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
                .drag_to(f32::from(event.position.x), this.panes(window))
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
