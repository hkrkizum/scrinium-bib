//! Keyboard reference and entry points for command search and assignment. The same chord can have different meanings
//! depending on which view has focus.
use super::{ACCENT, INK, LINE, TINT, label, rgb};
use crate::policy::keymap::{Action, Keymap};
use crate::ui::LibraryView;
use crate::ui::commands::ShortcutLabel as _;
use gpui::Context;
use gpui::{Div, FontWeight, Window, div, prelude::*, px};
use gpui_kit::{
    assets::IconName,
    component::{
        Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
};

type Group<'a> = (&'static str, &'a [(&'static str, &'static str)]);

const LIBRARY: &[Group<'static>] = &[
    (
        "cmd-commands",
        &[
            ("cmd-palette", "Ctrl+Shift+P"),
            ("shortcuts-title", "Ctrl+K Ctrl+S"),
            ("register", "Ctrl+N"),
        ],
    ),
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

const WRITING: &[Group<'static>] = &[
    (
        "shortcuts-project",
        &[
            ("shortcuts-cite", "Ctrl+Shift+C"),
            ("cmd-create-project", "Ctrl+Shift+N"),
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

fn column(groups: &[Group<'_>], keys: &Keymap) -> Div {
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
                .children(rows.iter().map(|(action, fallback)| {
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
                                .child(keys.display(action, fallback).to_string()),
                        )
                }))
        }))
}

pub(super) fn button(view: &LibraryView, palette: bool, cx: &Context<LibraryView>) -> Button {
    let (name, action, icon) = if palette {
        ("cmd-palette", Action::Palette, IconName::SquareTerminal)
    } else {
        ("shortcuts-title", Action::Help, IconName::Keyboard)
    };
    Button::new(name)
        .small()
        .ghost()
        .icon(icon)
        .tooltip(view.shortcuts.hint(name, action))
        .accessibility_label(label(name))
        .on_click(cx.listener(move |view, _, window, cx| view.execute(action, window, cx)))
}

pub(crate) fn open(view: &LibraryView, window: &mut Window, cx: &mut Context<LibraryView>) {
    let keys = view.shortcuts.keys.clone();
    let owner = cx.weak_entity();
    window.open_dialog(cx, move |dialog, window, _| {
        let wide = window.viewport_size().width >= px(960.);
        let extra = keys.extra();
        let mut groups = LIBRARY.to_vec();
        if !extra.is_empty() {
            groups.push(("cmd-custom", &extra));
        }
        let body = if wide {
            h_flex()
                .items_start()
                .gap_5()
                .child(column(&groups, &keys).min_w_0().flex_1())
                .child(column(WRITING, &keys).min_w_0().flex_1())
        } else {
            v_flex()
                .gap_3()
                .child(column(&groups, &keys))
                .child(column(WRITING, &keys))
        };
        let owner = owner.clone();
        dialog
            .title(label("shortcuts-title"))
            .centered()
            .w(px(if wide { 920. } else { 480. }))
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        Button::new("cmd-configure")
                            .small()
                            .primary()
                            .label(label("cmd-bindings"))
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                let owner = owner.clone();
                                window.defer(cx, move |window, cx| {
                                    let _ = owner.update(cx, |view, cx| {
                                        view.execute(Action::Bindings, window, cx)
                                    });
                                });
                            }),
                    )
                    .child(div().text_sm().child(label("cmd-device"))),
            )
            .child(body.flex_shrink_0())
    });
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
