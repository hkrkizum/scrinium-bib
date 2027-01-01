//! Move a live GPUI entity, including its draft, workers and close policy.
//! The library is always tab zero and owns the lifetime of the main window.
pub(super) mod dialog;
mod tabs;
use self::tabs::Tabs;
use super::{
    LibraryView, label,
    theme::{ACCENT, HOVER, INK, LINE, TINT, rgb},
};
use crate::widgets::dismiss::Hosts;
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
}
struct Host {
    main: AnyWindowHandle,
    desk: WeakEntity<Workspace>,
    // Builders run synchronously. Take the policy before returning to GPUI.
    building: Option<Guard>,
    moving: std::collections::HashSet<gpui::WindowId>,
}
impl Global for Host {}

pub(super) struct Workspace {
    split: Rc<std::cell::Cell<bool>>,
    library: WeakEntity<LibraryView>,
    tabs: Tabs,
    items: Vec<Panel>,
    pending: Option<EntityId>,
}

pub(super) fn main(
    library: Entity<LibraryView>,
    window: &Window,
    cx: &mut App,
) -> Entity<Workspace> {
    let split = library.read(cx).split.clone();
    let desk = cx.new(|_| Workspace {
        split,
        library: library.downgrade(),
        tabs: Tabs::default(),
        items: vec![Panel {
            view: library.into(),
            title: label("dock-library").into(),
            guard: None,
            restore: None,
            minimum: size(px(930.), px(640.)),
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

pub(super) fn width(window: &Window, cx: &App) -> gpui::Pixels {
    if is_main(window, cx) && workspace(cx).is_some_and(|d| d.read(cx).tabs.right.is_some()) {
        window.viewport_size().width / 2.
    } else {
        window.viewport_size().width
    }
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
        cx.global_mut::<Hosts>()
            .0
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
                desk.select(i, cx);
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
    fn changed(&self, cx: &mut Context<Self>) {
        self.split.set(self.tabs.right.is_some());
        let id = cx.global::<Host>().main.window_id();
        let hosts = &mut cx.global_mut::<Hosts>().0;
        for (i, panel) in self.items.iter().enumerate().skip(1) {
            hosts.insert(
                panel.view.entity_id(),
                (self.tabs.active == i).then_some(id),
            );
        }
        cx.notify();
    }
    fn select(&mut self, i: usize, cx: &mut Context<Self>) {
        self.tabs.select(i);
        self.changed(cx);
    }
    fn remove(&mut self, id: EntityId, cx: &mut Context<Self>) {
        if let Some(index) = self.index(id)
            && self.tabs.remove(index)
        {
            self.items.remove(index);
            self.changed(cx);
            if self.pending != Some(id) {
                let _ = self.library.update(cx, |view, cx| view.refresh_library(cx));
            }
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
            ..super::window_options()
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

impl Workspace {
    fn pane(&self, index: usize, cx: &Context<Self>) -> impl IntoElement {
        let item = &self.items[index];
        let min = if self.tabs.right.is_some() {
            item.minimum.width
        } else {
            px(0.)
        };
        let active = self.tabs.active == index;
        div()
            .id(("dock-pane", item.view.entity_id()))
            .min_w_0()
            .flex_1()
            .h_full()
            .overflow_x_scroll()
            .when(self.tabs.right.is_some(), |d| {
                d.border_t_2()
                    .border_color(rgb(if active { ACCENT } else { LINE }))
            })
            .capture_any_mouse_down(cx.listener(move |desk, _, _, cx| {
                if desk.tabs.active != index {
                    desk.select(index, cx);
                }
            }))
            .child(
                div()
                    .id("dock-dialog-body")
                    .size_full()
                    .min_w(min)
                    .when(item.restore.is_some(), |d| {
                        d.overflow_y_scroll().p_4().bg(rgb(0xffffff))
                    })
                    .child(item.view.clone()),
            )
    }
    fn strip(&self, cx: &Context<Self>) -> impl IntoElement {
        let mut tabs = h_flex()
            .id("dock-tabs")
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .h_full();
        for (index, panel) in self.items.iter().enumerate() {
            let active = self.tabs.active == index;
            let title = if index == 0 {
                label("dock-library").to_owned()
            } else {
                panel.title.clone()
            };
            tabs = tabs.child(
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
                    .when(active, |d| {
                        d.bg(rgb(TINT)).border_b_2().border_color(rgb(ACCENT))
                    })
                    .hover(|d| d.bg(rgb(TINT)))
                    .child(div().truncate().child(title))
                    .on_click(cx.listener(move |desk, _, w, cx| {
                        if !modal(w, cx) {
                            w.blur(cx);
                            desk.select(index, cx);
                        }
                    })),
            );
        }
        let single = self.tabs.right.is_none();
        h_flex()
            .h(px(34.))
            .flex_shrink_0()
            .w_full()
            .text_sm()
            .text_color(rgb(INK))
            .bg(rgb(HOVER))
            .border_b_1()
            .border_color(rgb(LINE))
            .pr_1()
            .child(tabs)
            .child(
                Button::new("dock-split")
                    .small()
                    .ghost()
                    .label(label(if single { "dock-split" } else { "dock-single" }))
                    .on_click(cx.listener(|desk, _, w, cx| {
                        if !modal(w, cx) {
                            desk.tabs.split(desk.items.len());
                            desk.changed(cx);
                        }
                    })),
            )
            .when(self.tabs.active != 0, |d| {
                d.child(
                    Button::new("dock-float")
                        .small()
                        .ghost()
                        .label(label(if self.items[self.tabs.active].restore.is_some() {
                            "dock-restore"
                        } else {
                            "dock-float"
                        }))
                        .on_click(cx.listener(|desk, _, w, cx| desk.detach(w, cx))),
                )
                .child(
                    Button::new("dock-close")
                        .small()
                        .ghost()
                        .icon(gpui_kit::assets::IconName::X)
                        .accessibility_label(label("dock-close"))
                        .tooltip(label("dock-close"))
                        .on_click(cx.listener(|desk, _, w, cx| {
                            if desk.pending.is_some() || modal(w, cx) {
                                return;
                            }
                            let item = &desk.items[desk.tabs.active];
                            if item.guard.as_ref().is_none_or(|guard| guard(w, cx)) {
                                desk.remove(item.view.entity_id(), cx);
                            }
                        })),
                )
            })
    }
}
impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .when(self.items.len() > 1, |d| d.child(self.strip(cx)))
            .child(
                h_flex()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .child(self.pane(self.tabs.left, cx))
                    .when_some(self.tabs.right, |d, i| {
                        d.child(div().w(px(2.)).h_full().bg(rgb(LINE)))
                            .child(self.pane(i, cx))
                    }),
            )
    }
}
