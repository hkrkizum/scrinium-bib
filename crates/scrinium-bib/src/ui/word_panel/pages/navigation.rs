//! Page navigation is scoped to this preview window.
use super::{Panel, flow, label};
use crate::ui::word_panel::Tray;
use gpui::{Context, Div, Entity, Focusable, Keystroke, Window, div, prelude::*, px};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
    },
};

impl Panel {
    pub(in crate::ui::word_panel) fn page_input(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let number = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(
            &number,
            window,
            |this, input, event: &InputEvent, window, cx| {
                let field = input.read(cx);
                if let InputEvent::PressEnter { .. } = event
                    && !field.is_composing()
                {
                    if let Some(page) = flow::number(&field.value(), this.pages.count()) {
                        this.pages.jump(page, cx);
                        window.blur(cx);
                        this.entering = false;
                    } else {
                        input.update(cx, |field, cx| field.select_all(window, cx));
                    }
                    cx.notify();
                } else if matches!(event, InputEvent::Blur) {
                    this.entering = false;
                    cx.notify();
                }
            },
        )
        .detach();
        number
    }

    fn enter_number(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.entering = true;
        self.number.update(cx, |field, cx| {
            field.set_value((self.pages.index + 1).to_string(), window, cx);
            field.focus(window, cx);
            field.select_all(window, cx);
        });
        cx.notify();
    }

    pub(in crate::ui::word_panel) fn page_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = key.modifiers;
        if m.alt
            || m.shift
            || !self.showing_pages()
            || self.tray != Tray::Closed
            || self.pages.count() == 0
        {
            return false;
        }
        if key.key == "g" && (m.control || m.platform) {
            self.enter_number(window, cx);
            return true;
        }
        if self.find.focused(window, cx) || self.number.read(cx).focus_handle(cx).is_focused(window)
        {
            return false;
        }
        if key.key == "c" && (m.control || m.platform) && self.session.current {
            return self.pages.copy(cx);
        }
        let next = match key.key.as_str() {
            "pageup" | "page_up" => self.pages.step(-1),
            "pagedown" | "page_down" => self.pages.step(1),
            "home" => Some(0),
            "end" => self.pages.count().checked_sub(1),
            _ => return false,
        };
        if let Some(n) = next {
            self.pages.jump(n, cx);
        }
        true
    }

    pub(in crate::ui::word_panel) fn navigation(&self, cx: &Context<Self>) -> Div {
        let row = h_flex().flex_shrink_0().gap_1();
        let count = self.pages.count();
        if count == 0 {
            return row;
        }
        let turn = |key: &'static str, icon: IconName, delta| {
            Button::new(key)
                .small()
                .ghost()
                .compact()
                .icon(icon)
                .tooltip(label(key))
                .disabled(self.pages.step(delta).is_none())
                .on_click(cx.listener(move |panel, _, _, cx| {
                    if let Some(index) = panel.pages.step(delta) {
                        panel.pages.jump(index, cx);
                    }
                }))
        };
        row.child(turn("page-prev", IconName::ChevronLeft, -1))
            .when(self.entering, |row| {
                row.child(
                    div().w(px(56.)).child(
                        Input::new(&self.number)
                            .small()
                            .aria_label(label("page-number")),
                    ),
                )
            })
            .when(!self.entering, |row| {
                row.child(
                    Button::new("page-number")
                        .compact()
                        .small()
                        .ghost()
                        .label(format!("{} / {count}", self.pages.index + 1))
                        .tooltip(label("page-number"))
                        .on_click(
                            cx.listener(|panel, _, window, cx| panel.enter_number(window, cx)),
                        ),
                )
            })
            .child(turn("page-next", IconName::ChevronRight, 1))
    }
}
