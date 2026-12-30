//! Review every record, including items beyond the excerpt in the style card.
use super::*;
use crate::ui::styles::{
    preflight::{self, Row},
    text::warning,
};
use gpui::{WeakEntity, uniform_list};
use gpui_kit::{
    base::SelectableText,
    component::{
        WindowExt as _,
        input::{InputEvent, InputState},
    },
};
use std::ops::Range;

struct Checklist {
    owner: WeakEntity<Manager>,
    generation: u64,
    rows: Vec<Row>,
    reasons: Vec<String>,
    query: Entity<InputState>,
    reason: Option<String>,
    selected: Option<usize>,
    editable: bool,
    flagged: usize,
}

impl Manager {
    pub(in crate::ui::styles) fn check_submission(
        &mut self,
        other: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx)
            || self.editor.is_some()
            || self.plan.is_some()
            || self.discard_stale(cx)
        {
            return;
        }
        let Some(output) = (if other {
            &self.comparison
        } else {
            &self.preview
        }) else {
            return;
        };
        let rows = preflight::rows(&self.works, &self.pages, output);
        let flagged = rows.iter().filter(|row| !row.issues.is_empty()).count();
        let mut reasons = Vec::new();
        for note in &output.warnings {
            if !reasons.contains(&note.message) {
                reasons.push(note.message.clone());
            }
        }
        let owner = cx.weak_entity();
        let panel = cx.new(|cx: &mut Context<Checklist>| {
            let query = cx.new(|cx| InputState::new(window, cx).placeholder(label("check-search")));
            cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.selected = None;
                    cx.notify();
                }
            })
            .detach();
            Checklist {
                owner,
                generation: self.runtime.generation,
                rows,
                reasons,
                query,
                reason: None,
                selected: None,
                editable: !self.sample,
                flagged,
            }
        });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title(label("check-title"))
                .centered()
                .w(px(764.))
                .child(panel.clone())
        });
    }
}

impl Checklist {
    fn filters(&self, count: usize, cx: &Context<Self>) -> Div {
        let title = self
            .reason
            .as_deref()
            .map(warning)
            .unwrap_or_else(|| label("check-all").to_owned());
        let view = cx.entity();
        let reasons = self.reasons.clone();
        let current = self.reason.clone();
        h_flex()
            .gap_2()
            .w_full()
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.query)
                        .small()
                        .cleanable(true)
                        .aria_label(label("check-search")),
                ),
            )
            .child(
                Button::new("check-reason")
                    .small()
                    .outline()
                    .dropdown_caret(true)
                    .label(short(&title, 28))
                    .tooltip(title)
                    .dropdown_menu(move |mut menu, _, _| {
                        menu = menu.max_h(px(290.)).scrollable(true);
                        for reason in std::iter::once(None).chain(reasons.iter().cloned().map(Some))
                        {
                            let name = reason
                                .as_deref()
                                .map(warning)
                                .unwrap_or_else(|| label("check-all").to_owned());
                            let view = view.clone();
                            menu = menu.item(
                                PopupMenuItem::new(short(&name, 58))
                                    .checked(reason == current)
                                    .on_click(move |_, _, cx| {
                                        view.update(cx, |this, cx| {
                                            this.reason.clone_from(&reason);
                                            this.selected = None;
                                            cx.notify();
                                        });
                                    }),
                            );
                        }
                        menu
                    }),
            )
            .child(caption(format!(
                "{} / {} {}",
                count,
                self.rows.len(),
                label("style-count")
            )))
    }

    fn line(&self, index: usize, active: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let work = &self.rows[index];
        let count = work.issues.len();
        v_flex()
            .id(("check-row", index))
            .w_full()
            .h(px(61.))
            .px_2()
            .gap_1()
            .justify_center()
            .rounded_md()
            .cursor_pointer()
            .when(active, |row| row.bg(rgb(TINT)))
            .when(!active, |row| row.hover(|row| row.bg(rgb(CANVAS))))
            .child(
                h_flex()
                    .w_full()
                    .gap_1()
                    .child(caption(format!("{}", work.item + 1)))
                    .child(strong(work.key.clone()).flex_1().min_w_0().truncate())
                    .when(count > 0, |line| {
                        line.child(
                            caption(format!("{} {}", label("style-warnings"), count))
                                .text_color(rgb(WARNING)),
                        )
                    }),
            )
            .child(caption(work.title.clone()).w_full().truncate())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(index);
                cx.notify();
            }))
    }

    fn detail(&self, index: usize) -> impl IntoElement + use<> {
        let row = &self.rows[index];
        let key = format!("{}   {}", row.item + 1, row.key);
        v_flex()
            .id(("check-detail", index))
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .gap_2()
            .px_2()
            .child(strong(key).text_color(rgb(ACCENT)).flex_none())
            .child(div().flex_none().child(row.title.clone()))
            .when(!row.locator.trim().is_empty(), |body| {
                body.child(
                    caption(format!("{}  {}", label("style-locator"), row.locator)).flex_none(),
                )
            })
            .when(row.issues.is_empty(), |body| {
                body.child(caption(label("check-none")))
            })
            .children(
                row.issues
                    .iter()
                    .map(|s| div().flex_none().text_color(rgb(WARNING)).child(warning(s))),
            )
            .child(caption(label("style-bibliography")).flex_none())
            .child(div().flex_none().child(SelectableText::new(
                ("checked-reference", index),
                row.printed.clone(),
            )))
    }

    fn jump(&mut self, row: usize, edit: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.query.read(cx).is_composing() {
            return;
        }
        let item = self.rows[row].item;
        window.close_dialog(cx);
        // A closed or refreshed preview cannot receive an old row action.
        let _ = self.owner.update(cx, |manager, cx| {
            if self.generation != manager.runtime.generation || manager.discard_stale(cx) {
                return;
            }
            manager.act(
                if edit {
                    Action::Open(item)
                } else {
                    Action::Item(item)
                },
                window,
                cx,
            );
            if !edit {
                manager
                    .locator
                    .update(cx, |input, cx| input.focus(window, cx));
            }
        });
    }

    fn footer(&self, selected: Option<usize>, cx: &Context<Self>) -> Div {
        h_flex()
            .w_full()
            .gap_2()
            .child(caption(format!(
                "{} {} / {} {}",
                label("check-flagged"),
                self.flagged,
                self.rows.len(),
                label("style-count")
            )))
            .child(div().flex_1())
            .when_some(selected, |footer, index| {
                footer
                    .child(
                        Button::new("check-jump")
                            .small()
                            .outline()
                            .label(label("check-jump"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.jump(index, false, window, cx)
                            })),
                    )
                    .when(self.editable, |footer| {
                        footer.child(
                            Button::new("check-edit")
                                .small()
                                .primary()
                                .label(label("style-edit"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.jump(index, true, window, cx)
                                })),
                        )
                    })
            })
            .child(
                Button::new("check-close")
                    .small()
                    .ghost()
                    .label(label("style-close"))
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
    }
}

impl Render for Checklist {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.query.read(cx).value();
        let visible: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                row.matches(query.trim(), self.reason.as_deref())
                    .then_some(i)
            })
            .collect();
        let selected = self
            .selected
            .filter(|i| visible.contains(i))
            .or_else(|| visible.first().copied());
        let count = visible.len();
        let list = uniform_list(
            ("check-list", count),
            count,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range
                    .filter_map(|i| visible.get(i).copied())
                    .map(|i| this.line(i, Some(i) == selected, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .w(px(263.))
        .h_full();
        v_flex()
            .gap_3()
            .w_full()
            .text_size(px(14.))
            .text_color(rgb(INK))
            .child(self.filters(count, cx))
            .child(
                h_flex()
                    .w_full()
                    .items_start()
                    .gap_2()
                    .h(px(316.))
                    .child(list)
                    .child(div().w(px(1.)).h_full().bg(rgb(LINE)))
                    .when_some(selected, |body, i| body.child(self.detail(i)))
                    .when(selected.is_none(), |body| {
                        body.child(caption(label("check-not-found")))
                    }),
            )
            .child(self.footer(selected, cx))
    }
}
