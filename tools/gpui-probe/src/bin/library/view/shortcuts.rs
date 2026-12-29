//! Read-only shortcut reference. The same chord can have different meanings
//! depending on which view has focus.
use super::{ACCENT, INK, LINE, TINT, label, rgb};
use gpui::{Div, FontWeight, Window, div, prelude::*, px};
use gpui_kit::{
    assets::IconName,
    component::{
        Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
};

type Group = (&'static str, &'static [(&'static str, &'static str)]);

const LIBRARY: &[Group] = &[
    (
        "shortcuts-search",
        &[
            ("shortcuts-focus", "Ctrl+F"),
            ("detailed-search", "Ctrl+Shift+F"),
            ("shortcuts-submit", "Enter"),
            ("shortcuts-results", "\u{2193}"),
            ("shortcuts-sort", "Ctrl+0"),
        ],
    ),
    (
        "shortcuts-list",
        &[
            ("shortcuts-move", "\u{2191} / \u{2193}"),
            ("shortcuts-page", "Page Up / Page Down"),
            ("shortcuts-ends", "Home / End"),
            ("shortcuts-scroll", "\u{2190} / \u{2192}"),
            ("shortcuts-extend", "shortcuts-move-keys"),
            ("shortcuts-toggle", "shortcuts-click"),
            ("shortcuts-check", "Space"),
            ("shortcuts-copy", "Ctrl+C"),
            ("shortcuts-files", "P"),
        ],
    ),
    (
        "shortcuts-detail",
        &[
            ("shortcuts-text", "Ctrl+C"),
            ("shortcuts-edit", "F2"),
            ("shortcuts-save", "Ctrl+S"),
            ("shortcuts-cancel", "Esc"),
        ],
    ),
];

const WRITING: &[Group] = &[
    (
        "shortcuts-project",
        &[
            ("shortcuts-cite", "Ctrl+Shift+C"),
            ("project-new-button", "Ctrl+Shift+P"),
            ("project-existing-title", "Ctrl+Shift+O"),
        ],
    ),
    (
        "shortcuts-pdf",
        &[
            ("shortcuts-pdf-enter", "Enter"),
            ("shortcuts-pdf-copy", "Ctrl+C"),
            ("shortcuts-pdf-close", "Esc"),
        ],
    ),
    (
        "shortcuts-preview",
        &[
            ("shortcuts-preview-search", "Ctrl+F"),
            ("shortcuts-preview-match", "Enter / Shift+Enter"),
            ("shortcuts-preview-jump", "Ctrl+G"),
            ("shortcuts-page", "Page Up / Page Down"),
            ("shortcuts-preview-zoom", "Ctrl++ / Ctrl+-"),
            ("shortcuts-preview-reset", "Ctrl+0"),
            ("shortcuts-text", "Ctrl+C"),
        ],
    ),
    (
        "shortcuts-dialog",
        &[("shortcuts-tab", "Tab"), ("shortcuts-close", "Esc")],
    ),
];

fn column(groups: &[Group]) -> Div {
    v_flex()
        .gap_3()
        .children(groups.iter().map(|(title, rows)| {
            v_flex()
                .flex_shrink_0()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .bg(rgb(TINT))
                        .text_color(rgb(ACCENT))
                        .rounded_md()
                        .px_2()
                        .py_1()
                        .child(label(title)),
                )
                .children(rows.iter().map(|(action, keys)| {
                    h_flex()
                        .px_2()
                        .gap_3()
                        .text_size(px(13.))
                        .text_color(rgb(INK))
                        .child(div().flex_1().min_w_0().child(label(action)))
                        .child(
                            div()
                                .flex_shrink_0()
                                .border_1()
                                .border_color(rgb(LINE))
                                .rounded_md()
                                .px_2()
                                .bg(rgb(super::HOVER))
                                .child(label(keys)),
                        )
                }))
        }))
}

pub(super) fn button(window: &Window) -> Button {
    Button::new("shortcuts")
        .small()
        .ghost()
        .icon(IconName::Keyboard)
        .when(window.viewport_size().width >= px(1400.), |button| {
            button.label(label("shortcuts-button"))
        })
        .tooltip(label("shortcuts-title"))
        .accessibility_label(label("shortcuts-title"))
        .on_click(|_, window, cx| {
            window.open_dialog(cx, |dialog, window, _| {
                let wide = window.viewport_size().width >= px(960.);
                let body = if wide {
                    h_flex()
                        .items_start()
                        .gap_5()
                        .child(column(LIBRARY).min_w_0().flex_1())
                        .child(column(WRITING).min_w_0().flex_1())
                } else {
                    v_flex()
                        .gap_3()
                        .child(column(LIBRARY))
                        .child(column(WRITING))
                };
                dialog
                    .title(label("shortcuts-title"))
                    .centered()
                    .w(px(if wide { 920. } else { 480. }))
                    .child(body.flex_shrink_0())
            });
        })
}

#[cfg(test)]
mod tests {
    use super::{LIBRARY, WRITING, label};
    use std::collections::HashSet;

    #[test]
    fn preview_help_lists_the_shortcuts_for_search_and_page_navigation() {
        let preview = WRITING
            .iter()
            .find(|(title, _)| *title == "shortcuts-preview");
        for key in ["Ctrl+F", "Ctrl+G", "Ctrl+0"] {
            assert!(preview.is_some_and(|(_, rows)| rows.iter().any(|(_, k)| *k == key)));
        }
    }

    #[test]
    fn shortcuts_are_localized_and_unambiguous_within_each_context() {
        for &(title, rows) in LIBRARY.iter().chain(WRITING) {
            assert_ne!(label(title), title);
            let mut seen = HashSet::new();
            for &(action, chord) in rows {
                assert_ne!(label(action), action);
                let keys = label(chord);
                assert!(!keys.is_empty() && !keys.starts_with("shortcuts-"));
                assert!(seen.insert(keys), "duplicate shortcut {keys} in {title}");
            }
        }
    }
}
