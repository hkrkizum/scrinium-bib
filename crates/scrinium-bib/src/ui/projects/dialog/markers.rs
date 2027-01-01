//! Shared by enrollment and editing. Only the confirmed syntax reaches disk.
use super::*;
use crate::services::operations::projects::Syntax;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Choice {
    Standard,
    Pandoc,
    Custom,
}

pub(super) struct MarkerFields {
    choice: Choice,
    open: Entity<InputState>,
    close: Entity<InputState>,
}

impl MarkerFields {
    pub(super) fn new(
        initial: Option<&Syntax>,
        window: &mut Window,
        cx: &mut Context<Create>,
    ) -> Self {
        let (choice, open, close) = match initial {
            Some(Syntax::Custom { open, close }) => (Choice::Custom, open.as_str(), close.as_str()),
            Some(Syntax::Pandoc) => (Choice::Pandoc, "{{", "}}"),
            _ => (Choice::Standard, "{{", "}}"),
        };
        let mut input = |value: &str| {
            let field = cx.new(|cx| InputState::new(window, cx).default_value(value.to_owned()));
            cx.subscribe_in(
                &field,
                window,
                |this, field, event, window, cx| match event {
                    InputEvent::Change => {
                        this.error = None;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. }
                        if this.impact.is_none() && !field.read(cx).is_composing() =>
                    {
                        this.save(window, cx);
                    }
                    _ => {}
                },
            )
            .detach();
            field
        };
        Self {
            choice,
            open: input(open),
            close: input(close),
        }
    }

    pub(super) fn value(&self, cx: &Context<Create>) -> Syntax {
        match self.choice {
            Choice::Standard => Syntax::Standard,
            Choice::Pandoc => Syntax::Pandoc,
            Choice::Custom => Syntax::Custom {
                open: self.open.read(cx).value().to_string(),
                close: self.close.read(cx).value().to_string(),
            },
        }
    }

    pub(super) fn composing(&self, cx: &Context<Create>) -> bool {
        self.choice == Choice::Custom
            && (self.open.read(cx).is_composing() || self.close.read(cx).is_composing())
    }

    pub(super) fn controls(&self, busy: bool, cx: &Context<Create>) -> gpui::Div {
        let sample = self.value(cx).format(&["Aoki2024".into()], None);
        let options = [
            (Choice::Standard, "project-syntax-standard"),
            (Choice::Pandoc, "project-syntax-pandoc"),
            (Choice::Custom, "project-syntax-custom"),
        ];
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(label("project-syntax-title"))
                    .children(options.map(|(choice, key)| {
                        let button = Button::new(key)
                            .small()
                            .disabled(busy)
                            .label(label(key))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.busy || this.markers.composing(cx) {
                                    return;
                                }
                                this.markers.choice = choice;
                                this.error = None;
                                if choice == Choice::Custom {
                                    this.markers
                                        .open
                                        .update(cx, |input, cx| input.focus(window, cx));
                                }
                                cx.notify();
                            }));
                        if self.choice == choice {
                            button.primary()
                        } else {
                            button.outline()
                        }
                    })),
            )
            .when(self.choice == Choice::Custom, |panel| {
                let mut row = h_flex().gap_2();
                for (key, input) in [
                    ("project-syntax-open", &self.open),
                    ("project-syntax-close", &self.close),
                ] {
                    row = row.child(label(key)).child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(input).aria_label(label(key)).disabled(busy)),
                    );
                }
                panel.child(row)
            })
            .child(match sample {
                Ok(text) => div()
                    .p_2()
                    .rounded_md()
                    .bg(rgb(TINT))
                    .text_color(rgb(ACCENT))
                    .child(format!("{}    {text}", label("project-syntax-sample"))),
                Err(_) => div()
                    .text_color(rgb(ERROR))
                    .child(label("project-syntax-error")),
            })
    }
}
