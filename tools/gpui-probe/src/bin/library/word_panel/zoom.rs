//! Shared zoom rules for the side-by-side document window.

use super::{Panel, label};
use gpui::{
    App, Context, Div, HitboxBehavior, Keystroke, ScrollEvent, Window, canvas, div, prelude::*, px,
};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable as _, Selectable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
    },
};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) enum Zoom {
    #[default]
    Width,
    Whole,
    Percent(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    In,
    Out,
    Reset,
    Width,
    Whole,
}

impl Zoom {
    pub(super) fn scale(self, viewport: [f32; 2], sheet: [f32; 2]) -> f32 {
        let horizontal = viewport[0] / sheet[0];
        match self {
            Self::Width => horizontal,
            Self::Whole => horizontal.min(viewport[1] / sheet[1]),
            Self::Percent(n) => f32::from(n) / 100.,
        }
        .max(0.001)
    }
}

fn step(value: u16, direction: i32, min: u16, max: u16) -> u16 {
    if (value >= max && direction > 0) || (value <= min && direction < 0) {
        return value;
    }
    let value = i32::from(value);
    let next = if direction > 0 {
        (value / 10 + 1) * 10
    } else {
        ((value - 1) / 10) * 10
    };
    next.clamp(i32::from(min), i32::from(max)) as u16
}

/// Keep the same document coordinate in the center, and keep either end pinned.
pub(super) fn anchor(before: f32, after: f32, view: f32, offset: f32) -> f32 {
    if before <= view || after <= view || offset >= 0. {
        return 0.;
    }
    if offset <= view - before {
        return view - after;
    }
    let middle = view / 2.;
    (middle - (middle - offset) * after / before).clamp(view - after, 0.)
}

/// On a narrow screen, centering the entire sheet at 100% can hide the
/// beginning of every line. Trim only the outer margin until the user pans.
pub(super) fn horizontal(before: f32, after: f32, view: f32, offset: f32) -> f32 {
    let initial = |width: f32| ((view - width) * 0.5).clamp(-0.1 * width, 0.);
    if before <= view || (offset - initial(before)).abs() < 1. {
        initial(after)
    } else {
        anchor(before, after, view, offset)
    }
}

fn shortcut(key: &Keystroke) -> Option<Change> {
    let m = key.modifiers;
    if m.alt || !(m.control || m.platform) {
        return None;
    }
    match key.key.as_str() {
        "=" | "+" | "plus" | "add" => Some(Change::In),
        "-" | "minus" | "subtract" => Some(Change::Out),
        "0" => Some(Change::Reset),
        _ => None,
    }
}

pub(super) fn listen(window: &Window, cx: &mut Context<Panel>) {
    let id = window.window_handle().window_id();
    let weak = cx.weak_entity();
    let keys = App::intercept_keystrokes(cx, move |event, window, cx| {
        if window.window_handle().window_id() != id
            || window.has_active_prompt()
            || window.has_active_dialog(cx)
        {
            return;
        }
        if let Some(change) = shortcut(&event.keystroke)
            && let Some(view) = weak.upgrade()
        {
            view.update(cx, |this, cx| {
                if this.zoomable() && !this.path.read(cx).is_composing() {
                    this.change_zoom(change, cx);
                    cx.stop_propagation();
                }
            });
        }
    });
    cx.on_release(move |_, _| drop(keys)).detach();
}

impl Panel {
    fn limits(&self) -> (u16, u16, u16) {
        if self.showing_pages() {
            (self.pages.percent(), 25, 400)
        } else {
            (self.text_scale, 50, 300)
        }
    }

    fn change_zoom(&mut self, change: Change, cx: &mut Context<Self>) {
        let (now, min, max) = self.limits();
        let next = match change {
            Change::In => Zoom::Percent(step(now, 1, min, max)),
            Change::Out => Zoom::Percent(step(now, -1, min, max)),
            Change::Reset => Zoom::Percent(100),
            Change::Width => Zoom::Width,
            Change::Whole => Zoom::Whole,
        };
        if matches!(change, Change::In | Change::Out) && next == Zoom::Percent(now) {
            return;
        }
        if self.showing_pages() {
            self.pages.zoom_to(next);
        } else if let Zoom::Percent(value) = next {
            self.text_size_changed(value, cx);
        }
        cx.notify();
    }

    // Capture above the document's own vertical scroller, only inside the sheet.
    pub(super) fn zoom_wheel(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let zoom = cx.listener(|this, event: &ScrollEvent, _, cx| {
            let y = event.delta.pixel_delta(px(16.)).y;
            if y != px(0.) {
                this.change_zoom(if y > px(0.) { Change::In } else { Change::Out }, cx);
                cx.stop_propagation();
            }
        });
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hit, window, _| {
                window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                    if phase.capture()
                        && (e.control || e.platform)
                        && !e.alt
                        && hit.should_handle_scroll(window)
                    {
                        zoom(e, window, cx);
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    pub(super) fn magnification(&self, cx: &Context<Self>) -> Div {
        let (value, min, max) = self.limits();
        let button = |key: &'static str, change: Change| {
            Button::new(key)
                .small()
                .ghost()
                .tooltip(label(key))
                .on_click(cx.listener(move |this, _, _, cx| this.change_zoom(change, cx)))
        };
        h_flex()
            .gap_1()
            .flex_shrink_0()
            .child(
                button("page-smaller", Change::Out)
                    .icon(IconName::Minus)
                    .disabled(value <= min),
            )
            .child(
                button("zoom-reset", Change::Reset)
                    .label(format!("{value}%"))
                    .compact()
                    .min_w(px(61.)),
            )
            .child(
                button("page-larger", Change::In)
                    .icon(IconName::Plus)
                    .disabled(value >= max),
            )
            .when(self.showing_pages(), |row| {
                row.child(div().h(px(16.)).w(px(1.)).bg(crate::theme::rgb(0xdce3e8)))
                    .child(
                        button("page-width", Change::Width)
                            .label(label("fit-width"))
                            .selected(self.pages.selected(Zoom::Width)),
                    )
                    .child(
                        button("page-whole", Change::Whole)
                            .label(label("fit-whole"))
                            .selected(self.pages.selected(Zoom::Whole)),
                    )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_tracks_column_width_or_height_until_manual_zoom() {
        let sheet = [800., 1120.];
        assert_eq!(Zoom::default().scale([500., 560.], sheet), 0.625);
        assert_eq!(Zoom::Whole.scale([500., 560.], sheet), 0.5);
        assert_eq!(Zoom::Whole.scale([400., 710.], sheet), 0.5);
        let manual = Zoom::Percent(125);
        assert_eq!(manual.scale([400., 560.], sheet), 1.25);
        assert_eq!(manual.scale([1024., 810.], sheet), 1.25);
    }

    #[test]
    fn zoom_steps_use_the_visible_size_and_stop_at_limits() {
        assert_eq!(step(63, 1, 25, 400), 70);
        assert_eq!(step(63, -1, 25, 400), 60);
        assert_eq!(step(25, -1, 25, 400), 25);
        assert_eq!(step(50, -1, 50, 300), 50);
        assert_eq!(step(300, 1, 50, 300), 300);
        assert_eq!(step(400, 1, 25, 400), 400);
        assert_eq!(step(412, 1, 25, 400), 412);
        assert_eq!(step(18, -1, 25, 400), 18);
    }

    #[test]
    fn reset_and_zoom_ignore_typing_without_the_modifier() {
        let mut key = gpui::Keystroke {
            key: "=".to_owned(),
            ..Default::default()
        };
        assert_eq!(shortcut(&key), None);
        key.modifiers.control = true;
        assert_eq!(shortcut(&key), Some(Change::In));
        key.key = "0".into();
        assert_eq!(shortcut(&key), Some(Change::Reset));
        key.key = "-".into();
        assert_eq!(shortcut(&key), Some(Change::Out));
        key.modifiers.alt = true;
        assert_eq!(shortcut(&key), None);
    }

    #[test]
    fn narrow_windows_keep_the_start_of_each_line_in_view_until_the_reader_pans() {
        let first = horizontal(520., 570., 520., 0.);
        assert_eq!(first, -25.);
        let actual = horizontal(570., 816., 520., first);
        assert!(actual < 0. && actual > -96.);
        assert!(horizontal(816., 900., 520., actual) > -106.);
        assert_eq!(horizontal(816., 520., 520., actual), 0.);
        assert_eq!(horizontal(816., 900., 520., -296.), -380.);
    }

    #[test]
    fn zooming_centers_the_same_region_without_losing_the_top_edge() {
        assert_eq!(anchor(800., 1600., 400., -300.), -800.);
        assert_eq!(anchor(800., 1600., 400., 0.), 0.);
        assert_eq!(anchor(800., 200., 400., -200.), 0.);
        assert_eq!(anchor(800., 1600., 400., -400.), -1200.);
    }
}
