//! Fields form one ordered bibliography branch per CSL type.
use super::controls::{picker, toggle};
use super::*;

fn arrow(
    key: &'static str,
    icon: IconName,
    edit: Edit,
    disabled: bool,
    cx: &Context<Manager>,
) -> Button {
    Button::new(key)
        .small()
        .outline()
        .icon(icon)
        .tooltip(label(key))
        .accessibility_label(label(key))
        .disabled(disabled)
        .on_click(
            cx.listener(move |this, _, window, cx| this.update_draft(edit.clone(), window, cx)),
        )
}

impl Draft {
    fn order(&self, busy: bool, cx: &Context<Manager>) -> Div {
        let state = &self.history.current;
        let index = state.index;
        let mut rows = v_flex()
            .id(format!("style-edit-fields-{}", state.kind))
            .track_scroll(&self.fields_scroll)
            .w_full()
            .max_h(px(190.))
            .overflow_y_scroll();
        for (i, slot) in state.slots().iter().enumerate() {
            let text = format!("{}{}{}", slot.prefix, label(&slot.field), slot.suffix);
            rows = rows.child(
                div()
                    .id(("style-edit-slot", i))
                    .h(px(30.))
                    .flex_none()
                    .w_full()
                    .when(i == index, |row| {
                        row.bg(rgb(crate::ui::theme::TINT)).text_color(rgb(ACCENT))
                    })
                    .when(!busy, |row| {
                        row.cursor_pointer()
                            .hover(|s| s.bg(rgb(crate::ui::theme::HOVER)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.update_draft(Edit::Select(i), window, cx)
                            }))
                    })
                    .child(
                        h_flex()
                            .size_full()
                            .px_2()
                            .gap_1()
                            .child(note((i + 1).to_string()).w(px(22.)))
                            .child(div().flex_1().min_w_0().truncate().child(text)),
                    ),
            )
        }
        let current = state
            .slots()
            .get(index)
            .map(|slot| label(&slot.field))
            .unwrap_or_default();
        let choices = state
            .slots()
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                (
                    format!("{}   {}", i + 1, label(&slot.field)),
                    Edit::Select(i),
                    i == index,
                )
            })
            .collect();
        let actions = h_flex()
            .gap_1()
            .child(picker("field", current, busy, choices, cx))
            .child(div().flex_1())
            .child(arrow(
                "move-up",
                IconName::ChevronUp,
                Edit::Move(-1),
                busy || index == 0,
                cx,
            ))
            .child(arrow(
                "move-down",
                IconName::ChevronDown,
                Edit::Move(1),
                busy || index + 1 >= state.slots().len(),
                cx,
            ))
            .child(arrow("delete", IconName::Trash, Edit::Delete, busy, cx));
        v_flex()
            .gap_2()
            .child(
                div()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(LINE))
                    .child(rows),
            )
            .child(actions)
            .child(self.affixes(busy))
            .child(note(label("conditional")))
            .child(note(label("conditional-example")))
    }

    pub(super) fn type_controls(&self, busy: bool, cx: &Context<Manager>) -> Div {
        let state = &self.history.current;
        let kinds = layout::TYPES
            .iter()
            .map(|&kind| {
                let suffix = if state.has_layout(kind) { "  *" } else { "" };
                (
                    format!("{}{suffix}", label(kind)),
                    Edit::Kind(kind),
                    kind == state.kind,
                )
            })
            .collect();
        let fields: Vec<_> = layout::FIELDS
            .iter()
            .copied()
            .filter(|field| state.available(field))
            .map(|field| (label(field).to_owned(), Edit::Add(field), false))
            .collect();
        let active = !state.slots().is_empty();
        v_flex()
            .w_full()
            .gap_3()
            .child(
                h_flex()
                    .gap_1()
                    .child(heading("type").flex_1())
                    .child(picker("type", label(state.kind), busy, kinds, cx)),
            )
            .child(toggle(
                "example-sparse",
                self.example().is_some_and(|e| e.sparse),
                Edit::Sparse,
                busy,
                cx,
            ))
            .child(note(label("custom-help")))
            .child(
                h_flex()
                    .gap_2()
                    .child(picker(
                        "add",
                        label("add"),
                        busy || fields.is_empty(),
                        fields,
                        cx,
                    ))
                    .child(div().flex_1())
                    .child(
                        command("standard", Edit::Standard, cx)
                            .ghost()
                            .disabled(busy || !active),
                    ),
            )
            .when(active, |view| view.child(self.order(busy, cx)))
            .when(!active, |view| view.child(note(label("original"))))
    }
}
