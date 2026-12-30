//! Preview just the start of a fully formatted result. IDs and numbering are
//! assigned by the engine before the display limit is applied.

use std::ops::Range;

use gpui::{FontStyle, HighlightStyle, UnderlineStyle, uniform_list};
use gpui_kit::{base::SelectableText, component::tooltip::Tooltip};
use reference_citation::{RichText, Run, Warning};

use super::*;

pub(super) const LIMIT: usize = 20;
type Span = (Range<usize>, HighlightStyle);

pub(super) fn paragraph(runs: &[Run]) -> (String, Vec<Span>) {
    let mut text = String::new();
    let mut spans = Vec::new();
    for run in runs.iter().filter(|run| !run.text.is_empty()) {
        let start = text.len();
        if run.superscript || run.subscript {
            text.push_str(&presentation::script(
                &run.text,
                run.superscript,
                run.subscript,
            ));
        } else {
            text.push_str(&run.text);
        }
        if run.italic || run.bold || run.url.is_some() {
            let link = run.url.is_some();
            let style = HighlightStyle {
                font_style: run.italic.then_some(FontStyle::Italic),
                font_weight: run.bold.then_some(FontWeight::BOLD),
                color: link.then(|| rgb(ACCENT).into()),
                underline: link.then(|| UnderlineStyle {
                    thickness: px(1.),
                    color: None,
                    wavy: false,
                }),
                ..Default::default()
            };
            spans.push((start..text.len(), style));
        }
    }
    (text, spans)
}

pub(super) fn notice(count: usize) -> Option<String> {
    (count > LIMIT).then(|| {
        format!(
            "{} {} / {} {}",
            label("style-limit"),
            LIMIT,
            count,
            label("style-limit-end")
        )
    })
}

fn block(key: &'static str, paragraphs: &[RichText]) -> Div {
    output_block(key, paragraphs, None)
}

pub(in crate::ui::styles) fn output_block(
    key: &'static str,
    paragraphs: &[RichText],
    copy: Option<Button>,
) -> Div {
    let citation = key == "style-citation";
    // Use a family with real italic faces and distinct range punctuation.
    // The Japanese UI face has no italics and can drop an en dash at 16 px.
    let mut face = gpui::font(if cfg!(target_os = "windows") {
        "Times New Roman"
    } else {
        "Liberation Serif"
    });
    face.fallbacks = Some(gpui::FontFallbacks::from_fonts(vec![
        "BIZ UDPGothic".into(),
        "Yu Gothic".into(),
    ]));
    v_flex()
        .flex_none()
        .w_full()
        .gap_2()
        .child(
            h_flex()
                .justify_between()
                .child(
                    caption(label(key))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(ACCENT)),
                )
                .children(copy),
        )
        .when_some(notice(paragraphs.len()), |column, text| {
            column.child(caption(text))
        })
        .children(
            paragraphs
                .iter()
                .take(LIMIT)
                .enumerate()
                .map(|(index, runs)| {
                    let (text, spans) = paragraph(runs);
                    div()
                        .w_full()
                        .flex_none()
                        .when(citation && paragraphs.len() > 1, |row| {
                            row.child(caption(format!("{} {}", label("site-position"), index + 1)))
                        })
                        .cursor_text()
                        .font(face.clone())
                        .text_size(px(if citation { 18. } else { 16. }))
                        .child(SelectableText::new((key, index), text).highlights(spans))
                }),
        )
}

fn details(info: &StyleInfo) -> String {
    let mut parts = vec![
        format!("ID  {}", info.id),
        format!(
            "{}  {}",
            label("style-updated"),
            info.updated.as_deref().unwrap_or(label("style-unknown"))
        ),
    ];
    if let Some(parent) = &info.parent {
        parts.push(format!("{}  {}", label("style-owner"), parent));
    }
    if !info.issn.is_empty() {
        parts.push(format!("ISSN  {}", info.issn.join(", ")));
    }
    if !info.fields.is_empty() {
        parts.push(format!(
            "{}  {}",
            label("style-subject"),
            info.fields.join(", ")
        ));
    }
    parts.join("\n")
}

impl Manager {
    fn warning_row(&self, index: usize, warning: &Warning, cx: &Context<Self>) -> Div {
        let example = self
            .editor
            .as_ref()
            .and_then(|draft| draft.example())
            .is_some();
        let work = self
            .works
            .iter()
            .enumerate()
            .find(|(_, item)| !example && item.id == warning.id);
        let key = work
            .map(|(_, item)| item.citation_key.as_str())
            .unwrap_or_else(|| label("style-examples"));
        let message = super::super::text::warning(&warning.message);
        let pages = if !example && warning.message == crate::ui::styles::preflight::LOCATOR {
            self.works
                .iter()
                .zip(&self.pages)
                .filter(|(record, page)| record.id == warning.id && !page.trim().is_empty())
                .map(|(_, page)| page.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            String::new()
        };
        let title = if pages.is_empty() {
            format!("{}  {}", key, message)
        } else {
            format!("{}  {} {}  {}", key, label("style-locator"), pages, message)
        };
        h_flex()
            .h(px(29.))
            .gap_1()
            .w_full()
            .child(
                caption(title.clone())
                    .text_color(rgb(WARNING))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .id(("warning-text", index))
                    .tooltip(move |window, cx| Tooltip::new(title.clone()).build(window, cx)),
            )
            .when_some(
                work.filter(|_| !self.sample && self.plan.is_none() && self.editor.is_none()),
                |row, (item, _)| {
                    row.child(
                        Button::new(("style-edit", index))
                            .small()
                            .ghost()
                            .icon(IconName::Pencil)
                            .accessibility_label(label("style-edit"))
                            .tooltip(label("style-edit"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.act(Action::Open(item), window, cx)
                            })),
                    )
                },
            )
    }

    fn warnings(&self, count: usize, other: bool, cx: &Context<Self>) -> Div {
        let rows = uniform_list(
            "style-warnings",
            count,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                let output = if other {
                    &this.comparison
                } else {
                    &this.preview
                };
                range
                    .filter_map(|index| {
                        output
                            .as_ref()?
                            .warnings
                            .get(index)
                            .map(|note| this.warning_row(index, note, cx))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .w_full()
        .h(px(count.min(3) as f32 * 29.));
        v_flex()
            .flex_none()
            .px_2()
            .py_1()
            .bg(rgb(0xfff6e9))
            .rounded_md()
            .child(
                caption(format!("{}  {}", label("style-warnings"), count)).text_color(rgb(WARNING)),
            )
            .child(rows)
    }

    fn card(&self, key: &'static str, info: &StyleInfo, other: bool, cx: &Context<Self>) -> Div {
        let output = if other {
            &self.comparison
        } else {
            &self.preview
        };
        let title = format!("{}   {}", label(key), info.title);
        let detail = details(info);
        let metadata = format!(
            "{}   {}   {}   {}",
            catalog::format_name(info.format.as_deref()),
            info.locale.as_deref().unwrap_or(label("style-unknown")),
            label(if info.builtin {
                "style-tested"
            } else {
                "style-untested"
            }),
            short(&info.revision, 12)
        );
        let mut content = v_flex()
            .id(format!("{}-{}", key, info.revision))
            .overflow_y_scroll()
            .size_full()
            .gap_3()
            .p_3()
            .child(
                v_flex()
                    .gap_1()
                    .w_full()
                    .flex_none()
                    .child(
                        h_flex()
                            .gap_1()
                            .items_start()
                            .child(strong(title).min_w_0().flex_1().text_size(px(16.)))
                            .when(
                                self.plan.is_none() && self.editor.is_none() && output.is_some(),
                                |row| {
                                    row.child(
                                        action("check-title", Action::Preflight(other), cx)
                                            .outline()
                                            .disabled(self.busy)
                                            .label(label("check-title"))
                                            .tooltip(label("check-help")),
                                    )
                                },
                            )
                            .child(
                                Button::new("style-details")
                                    .small()
                                    .ghost()
                                    .icon(IconName::Info)
                                    .accessibility_label(label("style-details"))
                                    .tooltip(detail),
                            ),
                    )
                    .child(caption(metadata)),
            )
            .child(div().w_full().h(px(1.)).flex_none().bg(rgb(LINE)));
        if let Some(output) = output {
            content = content
                .child(block("style-citation", &output.citations))
                .when(!output.warnings.is_empty(), |body| {
                    body.child(self.warnings(output.warnings.len(), other, cx))
                })
                .child(block("style-bibliography", &output.bibliography));
        } else {
            content = content.child(self.unavailable_preview());
        }
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .bg(rgb(PAPER))
            .rounded_lg()
            .border_1()
            .border_color(rgb(if other {
                LINE
            } else {
                crate::ui::theme::HANDLE
            }))
            .child(content)
    }

    fn unavailable_preview(&self) -> Div {
        caption(label(if self.busy {
            "style-pending"
        } else if self.editor.is_some() && self.plan.is_none() {
            "style-edit-pending"
        } else {
            "style-no-preview"
        }))
    }

    pub(super) fn previews(&self, layout: Layout, cx: &Context<Self>) -> Div {
        let mut cards = div()
            .flex()
            .items_stretch()
            .gap_3()
            .min_h_0()
            .flex_1()
            .w_full()
            .when(!layout.side_by_side, |view| view.flex_col());
        if self.editor.is_some()
            && let Some(original) = self.info(&self.selected)
        {
            let next = self
                .plan
                .as_ref()
                .and_then(|plan| plan.changes.first())
                .map(|c| &c.next)
                .unwrap_or(original);
            return cards
                .child(self.card("style-previous", original, true, cx))
                .child(self.card("style-next", next, false, cx));
        }
        if let Some(change) = self
            .plan
            .as_ref()
            .and_then(|plan| plan.changes.get(self.review))
        {
            if let Some(previous) = &change.previous {
                cards = cards.child(self.card("style-previous", previous, true, cx));
            }
            cards = cards.child(self.card("style-next", &change.next, false, cx));
            if !change.children.is_empty() {
                let names = change
                    .children
                    .iter()
                    .map(|id| {
                        self.info(id)
                            .map(|style| style.title.as_str())
                            .unwrap_or(id)
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                cards = v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap_2()
                    .child(
                        caption(format!("{}  {}", label("style-children"), names))
                            .text_color(rgb(WARNING))
                            .max_h(px(55.))
                            .id("style-children")
                            .overflow_y_scroll(),
                    )
                    .child(cards);
            }
            return cards;
        }
        if let Some(id) = &self.pinned {
            if id == &self.selected {
                cards = v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap_2()
                    .child(caption(label("style-pinned-hint")).text_color(rgb(ACCENT)));
            } else if let Some(other) = self.info(id) {
                cards = cards.child(self.card("style-pinned", other, true, cx));
            }
        }
        if let Some(active) = self.info(&self.selected) {
            cards.child(self.card("style-candidate", active, false, cx))
        } else {
            cards.child(self.unavailable_preview())
        }
    }
}
