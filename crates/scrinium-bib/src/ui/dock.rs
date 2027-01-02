//! Move a live GPUI entity, including its draft, workers and close policy.
//! The library is always tab zero and owns the lifetime of the main window.
pub(super) mod dialog;
mod tabs;
use self::tabs::Tabs;
use crate::widgets::dismiss::Hosts;
use crate::{
    i18n::label,
    widgets::theme::{ACCENT, HOVER, INK, LINE, TINT, rgb},
};
use gpui::{
    AnyView, AnyWindowHandle, App, Bounds, Context, Entity, EntityId, Global, Task, WeakEntity,
    Window, WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use gpui_kit::component::{
    Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use std::rc::Rc;

type Restore = Rc<dyn Fn(&mut Window, &mut App)>;
type Guard = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

#[derive(Clone)]
struct Panel {
    view: AnyView,
    title: String,
    guard: Option<Guard>,
    restore: Option<Restore>,
    minimum: gpui::Size<gpui::Pixels>,
    fixed_form: bool,
}
struct Host {
    main: AnyWindowHandle,
    desk: WeakEntity<Workspace>,
    // Builders run synchronously. Take the policy before returning to GPUI.
    building: Option<Guard>,
    moving: std::collections::HashSet<gpui::WindowId>,
}
impl Global for Host {}

pub(super) struct Bars {
    pub(super) primary_focus: gpui::FocusHandle,
    pub(super) navigation: AnyView,
    pub(super) status: AnyView,
}

pub(super) struct Workspace {
    bars: Bars,
    restore_primary: bool,
    split: Rc<std::cell::Cell<Option<gpui::Pixels>>>,
    dragging: bool,
    tabs: Tabs,
    items: Vec<Panel>,
    pending: Option<EntityId>,
}

pub(super) fn main(
    library: AnyView,
    split: Rc<std::cell::Cell<Option<gpui::Pixels>>>,
    bars: Bars,
    window: &Window,
    cx: &mut App,
) -> Entity<Workspace> {
    let desk = cx.new(|_| Workspace {
        bars,
        split,
        restore_primary: false,
        dragging: false,
        tabs: Tabs::default(),
        items: vec![Panel {
            view: library,
            title: label("dock-library").into(),
            guard: None,
            restore: None,
            minimum: size(px(930.), px(640.)),
            fixed_form: false,
        }],
        pending: None,
    });
    cx.set_global(Host {
        main: window.window_handle(),
        desk: desk.downgrade(),
        building: None,
        moving: Default::default(),
    });
    cx.set_global(Hosts::default());
    desk
}

fn workspace(cx: &App) -> Option<Entity<Workspace>> {
    cx.try_global::<Host>()?.desk.upgrade()
}

pub(super) fn moved(id: gpui::WindowId, cx: &mut App) -> bool {
    cx.global_mut::<Host>().moving.remove(&id)
}

pub(super) fn has_tabs(cx: &App) -> bool {
    workspace(cx).is_some_and(|desk| desk.read(cx).items.len() > 1)
}

pub(super) fn is_main(window: &Window, cx: &App) -> bool {
    cx.try_global::<Host>()
        .is_some_and(|h| h.main.window_id() == window.window_handle().window_id())
}

/// Application-owned destination for jobs that can outlive a docked tool.
pub(super) fn main_handle(cx: &App) -> AnyWindowHandle {
    cx.global::<Host>().main
}

/// Return the editor origin and width in logical window coordinates.
/// A floating window always owns its whole viewport.
pub(super) fn pane_bounds(window: &Window, id: EntityId, cx: &App) -> (gpui::Pixels, gpui::Pixels) {
    let width = window.viewport_size().width;
    if is_main(window, cx)
        && let Some(entity) = workspace(cx)
    {
        let desk = entity.read(cx);
        if let Some(right) = desk.tabs.right {
            let (a, b) = desk.tabs.widths(width.into());
            if desk.items[right].view.entity_id() == id {
                return (px(a + tabs::HANDLE), px(b));
            }
            if desk.items[desk.tabs.left].view.entity_id() == id {
                return (px(0.), px(a));
            }
        }
    }
    (px(0.), width)
}

pub(super) fn guard(cx: &mut App, check: impl Fn(&mut Window, &mut App) -> bool + 'static) {
    cx.global_mut::<Host>().building = Some(Rc::new(check));
}

fn modal(window: &mut Window, cx: &mut App) -> bool {
    window.has_active_prompt() || window.has_active_dialog(cx)
}

pub(super) fn open<V: Render>(
    options: WindowOptions,
    title: impl Into<String>,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<gpui::Result<(AnyWindowHandle, Entity<V>)>> {
    open_panel(options, title, false, cx, build)
}

// Forms with fixed-width fields can scroll inside their editor. Neither the
// group's tab strip nor the library participates in that scroll area.
pub(super) fn open_form<V: Render>(
    options: WindowOptions,
    title: impl Into<String>,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<gpui::Result<(AnyWindowHandle, Entity<V>)>> {
    open_panel(options, title, true, cx, build)
}

fn open_panel<V: Render>(
    options: WindowOptions,
    title: impl Into<String>,
    fixed_form: bool,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<gpui::Result<(AnyWindowHandle, Entity<V>)>> {
    let title = title.into();
    let minimum = options.window_min_size.unwrap_or(size(px(670.), px(500.)));
    let task = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title(&title);
        let view = build(window, cx);
        let panel = Panel {
            view: view.into(),
            title,
            guard: cx.global_mut::<Host>().building.take(),
            restore: None,
            minimum,
            fixed_form,
        };
        Popup::host(panel, window, cx)
    });
    cx.spawn(async move |cx| {
        let (win, popup) = task.await?;
        let view = cx
            .update(|cx| popup.read(cx).panel.view.clone())
            .downcast::<V>()
            .map_err(|_| std::io::Error::other("Unexpected panel type"))?;
        Ok((win, view))
    })
}

struct Popup {
    panel: Panel,
}
impl Popup {
    fn host(panel: Panel, w: &mut Window, cx: &mut App) -> Entity<Self> {
        if let Some(check) = panel.guard.clone() {
            w.on_window_should_close(cx, move |w, cx| check(w, cx));
        }
        let hosts = cx.global_mut::<Hosts>();
        hosts
            .visible
            .insert(panel.view.entity_id(), Some(w.window_handle()));
        hosts
            .active
            .insert(panel.view.entity_id(), Some(w.window_handle().window_id()));
        cx.new(|_| Self { panel })
    }

    fn pin(&self, window: &mut Window, cx: &mut App) {
        if modal(window, cx) {
            return;
        }
        let Some(desk) = workspace(cx) else {
            return;
        };
        let main = cx.global::<Host>().main;
        let item = self.panel.clone();
        let moved = main.update(cx, |_, w, cx| {
            if modal(w, cx) {
                return false;
            }
            desk.update(cx, |desk, cx| {
                let i = desk.items.len();
                desk.items.push(item);
                desk.pin(i, cx);
            });
            w.activate_window();
            true
        });
        if matches!(moved, Ok(true)) {
            cx.global_mut::<Host>()
                .moving
                .insert(window.window_handle().window_id());
            window.remove_window();
        }
    }
}
impl Render for Popup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.panel.view.clone()),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .h(px(29.))
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(HOVER))
                    .justify_end()
                    .px_2()
                    .child(
                        Button::new("dock-pin")
                            .small()
                            .ghost()
                            .label(label("dock-pin"))
                            .on_click(cx.listener(|this, _, w, cx| this.pin(w, cx))),
                    ),
            )
    }
}

pub(super) fn activate(id: EntityId, cx: &mut App) -> bool {
    let Some(desk) = workspace(cx) else {
        return false;
    };
    desk.update(cx, |desk, cx| {
        let Some(i) = desk.index(id) else {
            return false;
        };
        desk.select(i, cx);
        true
    })
}

/// Called after the panel has accepted an explicit close (including save prompts).
pub(super) fn close<T: 'static>(window: &mut Window, cx: &mut Context<T>) {
    finish(cx.entity_id(), window, cx);
}
pub(super) fn finish(id: EntityId, window: &mut Window, cx: &mut App) {
    if !is_main(window, cx) {
        window.remove_window();
        return;
    }
    cx.defer(move |cx| {
        if let Some(desk) = workspace(cx) {
            desk.update(cx, |desk, cx| desk.remove(id, cx));
        }
    });
}

impl Workspace {
    fn index(&self, id: EntityId) -> Option<usize> {
        self.items.iter().position(|p| p.view.entity_id() == id)
    }
    fn changed(&mut self, cx: &mut Context<Self>) {
        if self.tabs.right.is_none() {
            self.dragging = false;
            self.split.set(None);
        }
        let main = cx.global::<Host>().main;
        let id = main.window_id();
        let hosts = cx.global_mut::<Hosts>();
        for (i, panel) in self.items.iter().enumerate().skip(1) {
            hosts.visible.insert(
                panel.view.entity_id(),
                (self.tabs.left == i || self.tabs.right == Some(i)).then_some(main),
            );
            hosts.active.insert(
                panel.view.entity_id(),
                (self.tabs.active == i).then_some(id),
            );
        }
        cx.notify();
    }
    fn pin(&mut self, i: usize, cx: &mut Context<Self>) {
        self.tabs.pin(i);
        self.changed(cx);
    }
    fn select(&mut self, i: usize, cx: &mut Context<Self>) {
        self.tabs.select(i);
        self.changed(cx);
    }
    fn remove(&mut self, id: EntityId, cx: &mut Context<Self>) {
        let was_primary = self.tabs.active == 0;
        if let Some(index) = self.index(id)
            && self.tabs.remove(index, self.items.len())
        {
            self.items.remove(index);
            self.restore_primary |= !was_primary && self.tabs.active == 0;
            self.changed(cx);
        }
    }
    fn detach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending.is_some() || self.tabs.active == 0 || modal(window, cx) {
            return;
        }
        let panel = self.items[self.tabs.active].clone();
        let id = panel.view.entity_id();
        if let Some(restore) = panel.restore {
            self.pending = Some(id);
            self.remove(id, cx);
            self.pending = None;
            restore(window, cx);
            return;
        }
        self.pending = Some(id);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1160.), px(760.)),
                cx,
            ))),
            window_min_size: Some(panel.minimum),
            ..super::window::window_options()
        };
        let task = gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_window_title(&panel.title);
            Popup::host(panel, window, cx)
        });
        cx.spawn(async move |desk, cx| {
            let opened = task.await.is_ok();
            let _ = desk.update(cx, |desk, cx| {
                if opened {
                    desk.remove(id, cx);
                } else {
                    desk.changed(cx);
                }
                desk.pending = None;
            });
        })
        .detach();
    }
}

use gpui::{
    CursorStyle, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Orientation, Role,
    canvas,
};
use gpui_kit::assets::IconName;

#[derive(Clone)]
struct DraggedTab {
    id: EntityId,
    title: String,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(rgb(TINT))
            .text_color(rgb(INK))
            .px_3()
            .py_1()
            .max_w(px(240.))
            .truncate()
            .child(self.title.clone())
    }
}

impl Workspace {
    fn group(&self, index: usize, cx: &Context<Self>) -> impl IntoElement {
        let item = &self.items[index];
        let split = self.tabs.right.is_some();
        let secondary = self.tabs.secondary(index);
        // Clip both axes at the group boundary, including nested scroll views.
        v_flex()
            .id(("dock-pane", usize::from(secondary)))
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .when(self.items.len() > 1, |group| {
                group.child(self.strip(index, cx))
            })
            .child(
                div()
                    .id(("dock-editor", item.view.entity_id()))
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .when(split && item.fixed_form, |body| body.overflow_x_scroll())
                    .capture_any_mouse_down(cx.listener(move |desk, _, _, cx| {
                        if desk.tabs.active != index {
                            desk.select(index, cx);
                        }
                    }))
                    .child(
                        div()
                            .id("dock-dialog-body")
                            .size_full()
                            .when(split && item.fixed_form, |d| d.min_w(item.minimum.width))
                            .when(item.restore.is_some(), |d| {
                                d.overflow_y_scroll().p_4().bg(rgb(0xffffff))
                            })
                            .child(item.view.clone()),
                    ),
            )
    }

    fn strip(&self, visible: usize, cx: &Context<Self>) -> impl IntoElement {
        let secondary = self.tabs.secondary(visible);
        let single = self.tabs.right.is_none();
        let mut strip = h_flex()
            .id("dock-tabs")
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .h_full();
        for (index, panel) in self.items.iter().enumerate() {
            if self.tabs.secondary(index) != secondary {
                continue;
            }
            let title = if index == 0 {
                label("dock-library").to_owned()
            } else {
                panel.title.clone()
            };
            let dragged = DraggedTab {
                id: panel.view.entity_id(),
                title: title.clone(),
            };
            strip = strip.child(
                div()
                    .id(("dock-tab", index))
                    .flex_shrink_0()
                    .px_3()
                    .h_full()
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .max_w(px(230.))
                    .border_r_1()
                    .border_color(rgb(LINE))
                    .when(visible == index, |d| {
                        let line = if self.tabs.active == index {
                            ACCENT
                        } else {
                            LINE
                        };
                        d.bg(rgb(TINT)).border_b_2().border_color(rgb(line))
                    })
                    .hover(|d| d.bg(rgb(TINT)))
                    .child(div().truncate().child(title))
                    .when(!single, |d| {
                        d.on_drag(dragged, |tab, _, _, cx| cx.new(|_| tab.clone()))
                    })
                    .on_click(cx.listener(move |desk, _, w, cx| {
                        if !modal(w, cx) {
                            w.blur(cx);
                            desk.restore_primary = index == 0;
                            desk.select(index, cx);
                        }
                    })),
            );
        }
        h_flex()
            .id(("dock-strip", usize::from(secondary)))
            .h(px(34.))
            .flex_shrink_0()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .text_sm()
            .text_color(rgb(INK))
            .bg(rgb(HOVER))
            .border_b_1()
            .border_color(rgb(LINE))
            .pr_1()
            .when(!single, |bar| {
                bar.drag_over::<DraggedTab>(|style, _, _, _| style.bg(rgb(TINT)))
                    .on_drop(cx.listener(move |desk, tab: &DraggedTab, w, cx| {
                        if let Some(i) = desk.index(tab.id)
                            && desk.tabs.secondary(i) != secondary
                        {
                            desk.move_tab(i, w, cx);
                        }
                    }))
            })
            .child(strip)
            .when(!single, |bar| {
                bar.child(
                    Button::new("dock-move")
                        .small()
                        .ghost()
                        .icon(IconName::ArrowLeftRight)
                        .tooltip(label("dock-move"))
                        .accessibility_label(label("dock-move"))
                        .on_click(cx.listener(move |desk, _, w, cx| desk.move_tab(visible, w, cx))),
                )
            })
            .child(
                Button::new("dock-split")
                    .small()
                    .ghost()
                    .label(label(if single { "dock-split" } else { "dock-single" }))
                    .on_click(cx.listener(move |desk, _, w, cx| {
                        if !modal(w, cx) && desk.pending.is_none() {
                            w.blur(cx);
                            desk.restore_primary = visible == 0;
                            desk.tabs.select(visible);
                            desk.tabs.split(desk.items.len());
                            desk.changed(cx);
                        }
                    })),
            )
            .when(visible != 0, |d| {
                let key = if self.items[visible].restore.is_some() {
                    "dock-restore"
                } else {
                    "dock-float"
                };
                d.child(
                    Button::new("dock-float")
                        .small()
                        .ghost()
                        .when(single, |button| button.label(label(key)))
                        .when(!single, |button| {
                            button
                                .icon(IconName::ExternalLink)
                                .tooltip(label(key))
                                .accessibility_label(label(key))
                        })
                        .on_click(cx.listener(move |desk, _, w, cx| {
                            desk.select(visible, cx);
                            desk.detach(w, cx);
                        })),
                )
                .child(
                    Button::new("dock-close")
                        .small()
                        .ghost()
                        .icon(IconName::X)
                        .accessibility_label(label("dock-close"))
                        .tooltip(label("dock-close"))
                        .on_click(cx.listener(move |desk, _, w, cx| {
                            if desk.pending.is_some() || modal(w, cx) {
                                return;
                            }
                            let item = &desk.items[visible];
                            if item.guard.as_ref().is_none_or(|guard| guard(w, cx)) {
                                desk.remove(item.view.entity_id(), cx);
                            }
                        })),
                )
            })
    }

    fn move_tab(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.pending.is_none() && !modal(w, cx) {
            w.blur(cx);
            self.restore_primary = index == 0;
            self.tabs.move_across(index, self.items.len());
            self.changed(cx);
        }
    }

    fn divider(&self, cx: &Context<Self>) -> impl IntoElement {
        div()
            .id("dock-divider")
            .role(Role::Splitter)
            .aria_orientation(Orientation::Vertical)
            .aria_label(label("dock-resize"))
            .h_full()
            .w(px(tabs::HANDLE))
            .flex_shrink_0()
            .bg(rgb(LINE))
            .cursor_col_resize()
            .hover(|d| d.bg(rgb(ACCENT)))
            .when(self.dragging, |d| d.bg(rgb(ACCENT)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|desk, event: &MouseDownEvent, w, cx| {
                    if event.click_count == 2 {
                        desk.dragging = false;
                        desk.tabs.reset();
                    } else {
                        desk.dragging = true;
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }

    fn stop_resize(&mut self, event: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.dragging && event.button == MouseButton::Left {
            self.tabs
                .resize(w.viewport_size().width.into(), event.position.x.into());
            self.dragging = false;
            cx.notify();
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Restore the shortcut scope only on a tab transition. A click
        // inside an already visible group owns its own focus target.
        if std::mem::take(&mut self.restore_primary) && self.tabs.active == 0 && !modal(w, cx) {
            self.bars.primary_focus.focus(w, cx);
        }
        let width = w.viewport_size().width;
        let mut root = h_flex()
            .w_full()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .capture_any_mouse_up(cx.listener(Self::stop_resize))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::stop_resize));
        if let Some(right) = self.tabs.right {
            let (a, b) = self.tabs.widths(width.into());
            self.split
                .set(Some(px(if self.tabs.secondary(0) { b } else { a })));
            let group = |index, width| {
                div()
                    .w(px(width))
                    .h_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(self.group(index, cx))
            };
            root = root
                .child(group(self.tabs.left, a))
                .child(self.divider(cx))
                .child(group(right, b));
        } else {
            self.split.set(None);
            root = root.child(self.group(self.tabs.left, cx));
        }
        if self.dragging {
            let update = cx.listener(|desk, event: &MouseMoveEvent, w, cx| {
                if desk.dragging {
                    if event.dragging() {
                        desk.tabs
                            .resize(w.viewport_size().width.into(), event.position.x.into());
                    } else {
                        desk.dragging = false;
                    }
                    cx.notify();
                }
            });
            root = root.child(
                canvas(
                    |_, _, _| (),
                    move |_, _, w, _| {
                        w.set_window_cursor_style(CursorStyle::ResizeColumn);
                        w.on_mouse_event(move |event: &MouseMoveEvent, phase, w, cx| {
                            if phase.capture() {
                                update(event, w, cx);
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            );
        }
        v_flex()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .child(self.bars.navigation.clone())
            .child(root)
            .child(self.bars.status.clone())
    }
}
