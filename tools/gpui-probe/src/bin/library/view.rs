//! GPUI presentation. Rendering reads the last accepted page, never the store.

mod sidebar;

use gpui::{Context, Div, FontWeight, Window, div, prelude::*, px, rgb, uniform_list};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, Textarea},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
};
use reference_application::SearchSort;
use reference_domain::{Author, LabelKind, Reference, ReferenceKind};

use crate::{
    AuthorFields, Editor, LibraryView, TextField, label, pagination,
    worker::{Scope, SearchField},
};

pub(super) const ACCENT: u32 = 0x14796a;
const INK: u32 = 0x1c303f;
const MUTED: u32 = 0x566976;
const LINE: u32 = 0xdce3e8;
const TINT: u32 = 0xe2f3ee;
const PAPER: u32 = 0xffffff;
const ERROR: u32 = 0xb43527;

fn heading(text: &'static str) -> Div {
    div()
        .text_size(px(20.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label(text))
}

fn caption(text: &'static str) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(MUTED))
        .child(label(text))
}

fn choice(name: &'static str, active: bool) -> Button {
    Button::new(name).small().label(label(name)).map(|button| {
        if active {
            button.primary()
        } else {
            button.ghost()
        }
    })
}

fn header(view: &LibraryView, narrow: bool, cx: &Context<LibraryView>) -> Div {
    h_flex()
        .h(px(64.))
        .flex_shrink_0()
        .px_6()
        .gap_3()
        .bg(rgb(PAPER))
        .border_b_1()
        .border_color(rgb(LINE))
        .child(
            h_flex()
                .justify_center()
                .size(px(34.))
                .rounded_lg()
                .bg(rgb(ACCENT))
                .text_color(rgb(PAPER))
                .text_size(px(21.))
                .child(IconName::LibraryBig),
        )
        .child(
            div()
                .font_weight(FontWeight::BOLD)
                .text_size(px(21.))
                .child("Scrinium"),
        )
        .child(div().flex_1())
        .when(narrow && !view.in_trash(), |bar| {
            bar.child(
                Button::new("switch-panel")
                    .outline()
                    .disabled(view.editor.saving)
                    .label(label(if view.show_editor {
                        "organize"
                    } else if view.editing.is_some() {
                        "editing"
                    } else {
                        "register"
                    }))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_editor = !this.show_editor;
                        cx.notify();
                    })),
            )
        })
        .child(
            h_flex()
                .gap_2()
                .text_color(rgb(MUTED))
                .child(IconName::HardDrive)
                .child(caption("local")),
        )
}

impl Editor {
    fn input(&self, id: &'static str, state: &TextField) -> Input {
        Input::new(&state.input)
            .aria_label(label(id))
            .disabled(self.saving)
    }

    fn field(&self, id: &'static str, state: &TextField) -> Div {
        v_flex()
            .gap_1()
            .min_w_0()
            .flex_1()
            .child(caption(id))
            .child(self.input(id, state))
    }
}

impl LibraryView {
    fn authors(&self, cx: &Context<Self>) -> Div {
        let editor = &self.editor;
        let header = h_flex().justify_between().child(caption("author")).child(
            Button::new("add-author")
                .small()
                .ghost()
                .icon(IconName::Plus)
                .label(label("add-author"))
                .disabled(editor.saving)
                .on_click(cx.listener(|this, _, window, cx| {
                    let row = AuthorFields::new(None, window, cx);
                    row.family
                        .input
                        .update(cx, |field, cx| field.focus(window, cx));
                    this.editor.authors.push(row);
                    cx.notify();
                })),
        );
        let rows = editor.authors.iter().enumerate().map(|(index, row)| {
            let controls = h_flex()
                .gap_1()
                .child(
                    div()
                        .text_color(rgb(MUTED))
                        .text_size(px(13.))
                        .child((index + 1).to_string()),
                )
                .children([("person", false), ("group", true)].map(|(name, group)| {
                    choice(name, row.organization == group)
                        .disabled(editor.saving)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(row) = this.editor.authors.get_mut(index) {
                                row.organization = group;
                                cx.notify();
                            }
                        }))
                }))
                .child(div().flex_1())
                .when(editor.authors.len() > 1, |bar| {
                    bar.children(
                        [
                            ("earlier", IconName::ChevronUp, index.checked_sub(1)),
                            (
                                "later",
                                IconName::ChevronDown,
                                (index + 1 < editor.authors.len()).then_some(index + 1),
                            ),
                        ]
                        .map(|(name, icon, target)| {
                            Button::new(name)
                                .small()
                                .ghost()
                                .icon(icon)
                                .accessibility_label(label(name))
                                .tooltip(label(name))
                                .disabled(editor.saving || target.is_none())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let rows = &mut this.editor.authors;
                                    if let Some(other) = target
                                        && index < rows.len()
                                        && other < rows.len()
                                    {
                                        rows.swap(index, other);
                                        let mut order: Vec<_> = (0..rows.len()).collect();
                                        order.swap(index, other);
                                        crate::form::relink(&mut this.editor.metadata, &order);
                                        cx.notify();
                                    }
                                }))
                        }),
                    )
                })
                .child(
                    Button::new("remove-author")
                        .small()
                        .ghost()
                        .icon(IconName::X)
                        .tooltip(label("remove-author"))
                        .accessibility_label(label("remove-author"))
                        .disabled(editor.saving)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if index < this.editor.authors.len() {
                                let mut order: Vec<_> = (0..this.editor.authors.len()).collect();
                                order.remove(index);
                                crate::form::relink(&mut this.editor.metadata, &order);
                                this.editor.authors.remove(index);
                                cx.notify();
                            }
                        })),
                );
            let fields = if row.organization {
                h_flex().child(editor.input("organization", &row.group))
            } else {
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(editor.input("family", &row.family)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(editor.input("given", &row.given)),
                    )
            };
            v_flex()
                .id(("author", index))
                .gap_1()
                .child(controls)
                .child(fields)
        });
        v_flex().flex_none().gap_2().child(header).children(rows)
    }

    fn editor(&self, cx: &Context<Self>) -> Div {
        let editing = self.editing.is_some();
        let editor = &self.editor;
        let kinds = [
            ("journal", ReferenceKind::JournalArticle),
            ("book", ReferenceKind::Book),
            ("chapter", ReferenceKind::Chapter),
            ("report", ReferenceKind::Report),
            ("other", ReferenceKind::Other),
        ];
        let kind = v_flex()
            .gap_1()
            .child(caption("type"))
            .child(h_flex().gap_1().children(kinds.map(|(name, kind)| {
                choice(name, editor.kind == kind)
                    .disabled(editor.saving)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.editor.kind = kind;
                        cx.notify();
                    }))
            })));
        let key_label = if editing { "key-fixed" } else { "key-required" };
        let key = v_flex()
            .gap_1()
            .min_w_0()
            .flex_1()
            .child(caption(key_label))
            .child(editor.input(key_label, &editor.key).readonly(editing));
        let actions = h_flex()
            .gap_3()
            .child(
                Button::new("clear")
                    .outline()
                    .label(label(if editing { "cancel" } else { "clear" }))
                    .disabled(editor.saving)
                    .on_click(cx.listener(|this, _, window, cx| this.reset_editor(window, cx))),
            )
            .child(
                Button::new("save")
                    .flex_1()
                    .primary()
                    .icon(if editing {
                        IconName::Check
                    } else {
                        IconName::Plus
                    })
                    .label(label(if editor.saving {
                        "saving"
                    } else if editing {
                        "update"
                    } else {
                        "save"
                    }))
                    .disabled(editor.saving || self.unavailable)
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            );
        v_flex()
            .w(px(396.))
            .h_full()
            .flex_shrink_0()
            .border_l_1()
            .border_color(rgb(LINE))
            .bg(rgb(PAPER))
            .child(
                v_flex()
                    .id(if editing { "edit-form" } else { "form" })
                    .overflow_y_scroll()
                    .flex_1()
                    .min_h_0()
                    .p_6()
                    .gap_3()
                    .child(
                        h_flex()
                            .justify_between()
                            .child(heading(if editing { "editing" } else { "register" }))
                            .child(caption("required")),
                    )
                    .child(kind)
                    .child(editor.field("title-required", &editor.title).flex_none())
                    .child(
                        h_flex()
                            .gap_3()
                            .child(key)
                            .child(editor.field("year", &editor.year).flex_none().w(px(102.))),
                    )
                    .child(self.authors(cx))
                    .child(editor.field("container", &editor.container).flex_none())
                    .child(
                        h_flex()
                            .flex_none()
                            .gap_3()
                            .child(editor.field("DOI", &editor.doi))
                            .child(editor.field("PMID", &editor.pmid).flex_none().w(px(124.))),
                    )
                    .child(
                        v_flex()
                            .flex_none()
                            .gap_1()
                            .child(caption("abstract"))
                            .child(
                                Textarea::new(&editor.abstract_text)
                                    .h(px(94.))
                                    .aria_label(label("abstract"))
                                    .disabled(editor.saving),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .px_6()
                    .pb_6()
                    .pt_3()
                    .gap_2()
                    .when_some(editor.message, |panel, message| {
                        panel.child(
                            div()
                                .text_size(px(13.))
                                .text_color(rgb(if matches!(message, "saved" | "edited") {
                                    ACCENT
                                } else {
                                    ERROR
                                }))
                                .child(label(message)),
                        )
                    })
                    .child(actions),
            )
    }

    fn field_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let selected = self.query.field;
        let view = cx.entity();
        Button::new("search-field")
            .outline()
            .w(px(114.))
            .label(label(selected.labels().0))
            .accessibility_label(label("search-field"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.min_w(px(176.)).label(label("search-contains"));
                for field in [
                    SearchField::Title,
                    SearchField::Author,
                    SearchField::Container,
                    SearchField::Abstract,
                    SearchField::Tag,
                    SearchField::Year,
                    SearchField::Doi,
                    SearchField::Pmid,
                    SearchField::CitationKey,
                ] {
                    if field == SearchField::Year {
                        menu = menu.separator().label(label("search-exact"));
                    }
                    let (name, hint) = field.labels();
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label(name))
                            .checked(field == selected)
                            .on_click(move |_, window, cx| {
                                view.update(cx, |this, cx| {
                                    if this.search.read(cx).is_composing() {
                                        return;
                                    }
                                    this.query.field = field;
                                    this.search.update(cx, |input, cx| {
                                        input.set_placeholder(label(hint), window, cx);
                                        input.focus(window, cx);
                                    });
                                    this.search(cx);
                                })
                            }),
                    );
                }
                menu
            })
    }

    fn tools(&self, cx: &Context<Self>) -> Div {
        let scope = self
            .classification
            .labels
            .iter()
            .find(|item| Scope::Label(item.id) == self.query.scope);
        let sort = h_flex().gap_1().children(
            [
                ("registered-order", SearchSort::Registration),
                ("year-order", SearchSort::YearDescending),
                ("title-order", SearchSort::Title),
            ]
            .map(|(name, sort)| {
                choice(name, self.query.sort == sort).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.query.sort = sort;
                        this.load(0, cx);
                    },
                ))
            }),
        );
        v_flex()
            .gap_5()
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(20.))
                            .child(scope.map(|item| item.name.clone()).unwrap_or_else(|| {
                                label(if self.in_trash() { "trash" } else { "library" }).to_owned()
                            })),
                    )
                    .when_some(self.results.current(), |row, page| {
                        row.child(
                            div()
                                .rounded_full()
                                .bg(rgb(TINT))
                                .text_color(rgb(ACCENT))
                                .px_2()
                                .py_1()
                                .text_size(px(13.))
                                .child(format!("{} {}", page.total, label("count"))),
                        )
                    })
                    .child(div().flex_1())
                    .child(sort),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(self.field_menu(cx))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.search)
                                .aria_label(label("search"))
                                .cleanable(true)
                                .prefix(IconName::Search),
                        ),
                    )
                    .child(
                        Button::new("search")
                            .primary()
                            .label(label("search"))
                            .on_click(cx.listener(|this, _, _, cx| this.search(cx))),
                    ),
            )
    }

    fn row(&self, work: &Reference, cx: &Context<Self>) -> impl IntoElement + use<> {
        let id = work.id;
        let selection = &self.classification.selection;
        let labels = self
            .classification
            .labels
            .iter()
            .filter(|item| selection.contains(id, item.id))
            .map(|item| match item.kind {
                LabelKind::Tag => format!("#{}", item.name),
                LabelKind::Collection => item.name.clone(),
            })
            .collect::<Vec<_>>()
            .join("    ");
        let bib = &work.bibliography;
        let authors = bib
            .authors
            .iter()
            .map(|author| match author {
                Author::Organization(name) => name.clone(),
                Author::Person { family, given } => format!("{family} {given}").trim().to_string(),
            })
            .collect::<Vec<_>>()
            .join(", ");
        let details = [
            Some(authors),
            bib.year.map(|year| year.to_string()),
            bib.container_title.clone(),
        ]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("  /  ");
        let key = work.citation_key.as_str().to_owned();
        let checked = selection.checked.contains(&id);
        let highlighted = if self.in_trash() {
            checked
        } else {
            self.selected == Some(id)
        };
        h_flex()
            .id(("row", id.0 as u64))
            .w_full()
            .h(px(90.))
            .gap_3()
            .px_3()
            .border_b_1()
            .border_color(rgb(LINE))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(0xf1f7f6)))
            .when(highlighted, |row| row.bg(rgb(TINT)))
            .child(
                Checkbox::new("check")
                    .checked(checked)
                    .accessibility_label(label("select-work"))
                    .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                        this.classification.selection.set(id, *checked);
                        if this.classification.form.is_none() {
                            this.classification.feedback = None;
                        }
                        cx.notify();
                    })),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(bib.title.clone()),
                    )
                    .when(!details.is_empty(), |col| {
                        col.child(
                            div()
                                .truncate()
                                .text_color(rgb(MUTED))
                                .text_size(px(13.))
                                .child(details),
                        )
                    })
                    .when(!labels.is_empty(), |col| {
                        col.child(
                            div()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(ACCENT))
                                .child(labels),
                        )
                    }),
            )
            .child(
                div()
                    .max_w(px(122.))
                    .truncate()
                    .text_size(px(13.))
                    .text_color(rgb(ACCENT))
                    .child(key),
            )
            .when(!self.in_trash(), |row| {
                row.child(
                    Button::new("edit")
                        .small()
                        .ghost()
                        .icon(IconName::Pencil)
                        .label(label("edit"))
                        .tooltip(label("edit-hint"))
                        .disabled(
                            self.editing.is_some()
                                || self.editor.saving
                                || self.unavailable
                                || self.classification.busy(),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.begin_edit(id, window, cx);
                        })),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.in_trash() {
                    // A checkbox click can reach the row too. Use the rendered
                    // value so both handlers target the same state.
                    this.classification.selection.set(id, !checked);
                    this.classification.feedback = None;
                } else {
                    this.selected = Some(id);
                }
                cx.notify();
            }))
    }

    fn trash_actions(&self, cx: &Context<Self>) -> Div {
        let panel = &self.classification;
        let count = panel.selection.checked.len();
        let disabled =
            count == 0 || panel.busy() || self.unavailable || self.results.current().is_none();
        let bar = h_flex()
            .flex_shrink_0()
            .gap_3()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(rgb(LINE));
        if panel.selection.confirming_delete() {
            // Put cancel where the initiating button was. A second click in
            // the same position must never confirm an irreversible action.
            bar.bg(rgb(0xfff4ef))
                .child(
                    div()
                        .flex_1()
                        .text_color(rgb(ERROR))
                        .text_size(px(14.))
                        .child(format!("{count} {}", label("delete-warning"))),
                )
                .child(
                    Button::new("delete-confirm")
                        .danger()
                        .label(label("delete-confirm"))
                        .disabled(disabled || self.editing_checked())
                        .on_click(cx.listener(|this, _, _, cx| this.delete_confirmed(cx))),
                )
                .child(
                    Button::new("cancel-delete")
                        .outline()
                        .w(px(130.))
                        .label(label("cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.classification.selection.cancel_delete();
                            cx.notify();
                        })),
                )
        } else {
            bar.child(
                caption(if self.editing_checked() {
                    "edit-in-trash"
                } else {
                    "trash-hint"
                })
                .flex_1(),
            )
            .child(
                Button::new("restore")
                    .primary()
                    .icon(IconName::Undo2)
                    .label(label("restore"))
                    .disabled(disabled)
                    .on_click(cx.listener(|this, _, _, cx| this.restore_checked(cx))),
            )
            .child(
                Button::new("delete-request")
                    .outline()
                    .w(px(130.))
                    .icon(IconName::Trash)
                    .label(label("delete-request"))
                    .disabled(disabled || self.editing_checked())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.classification.selection.request_delete();
                        cx.notify();
                    })),
            )
        }
    }

    fn page_controls(&self, total: u64, end: u64, cx: &Context<Self>) -> Div {
        let pages = pagination::page_count(total);
        let target = self.page_target(cx);
        h_flex()
            .gap_1()
            .flex_shrink_0()
            .child(
                Button::new("prev")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronLeft)
                    .tooltip(label("prev"))
                    .accessibility_label(label("prev"))
                    .disabled(self.query.offset == 0)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.load(this.query.offset.saturating_sub(this.query.limit), cx)
                    })),
            )
            .child(
                div().w(px(66.)).child(
                    Input::new(&self.page_input)
                        .small()
                        .aria_label(label("page-number"))
                        .disabled(pages == 1),
                ),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(if target.is_none() { ERROR } else { MUTED }))
                    .child(format!("/ {pages}")),
            )
            .child(
                Button::new("jump")
                    .outline()
                    .small()
                    .label(label("jump"))
                    .disabled(target.is_none() || target == Some(self.query.offset))
                    .on_click(cx.listener(|this, _, _, cx| this.jump_to_page(cx))),
            )
            .child(
                Button::new("next")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronRight)
                    .tooltip(label("next"))
                    .accessibility_label(label("next"))
                    .disabled(end >= total)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.load(this.query.offset.saturating_add(this.query.limit), cx)
                    })),
            )
    }

    fn list(&self, cx: &Context<Self>) -> Div {
        let panel = v_flex()
            .flex_1()
            .min_h_0()
            .bg(rgb(PAPER))
            .border_1()
            .border_color(rgb(LINE))
            .rounded_lg()
            .overflow_hidden();
        let page = self.results.current();
        if let Some(page) = page
            && !page.records.is_empty()
        {
            let list = uniform_list(
                ("works", self.query.generation),
                page.records.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    this.results
                        .current()
                        .and_then(|page| page.records.get(range))
                        .unwrap_or_default()
                        .iter()
                        .map(|work| this.row(work, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.list_scroll)
            .flex_1()
            .w_full()
            .min_h_0();
            let start = self.query.offset;
            let end = u64::from(start) + page.records.len() as u64;
            let checked = self.classification.selection.checked.len();
            let select_page = Checkbox::new("select-page")
                .label(label("select-page"))
                .checked(checked == page.records.len())
                .indeterminate(checked != 0 && checked < page.records.len())
                .on_change(cx.listener(|this, checked: &bool, _, cx| {
                    if let Some(page) = this.results.current() {
                        for work in &page.records {
                            this.classification.selection.set(work.id, *checked);
                        }
                        if this.classification.form.is_none() {
                            this.classification.feedback = None;
                        }
                        cx.notify();
                    }
                }));
            let pager = h_flex()
                .flex_wrap()
                .flex_shrink_0()
                .justify_between()
                .gap_2()
                .px_3()
                .py_2()
                .border_t_1()
                .border_color(rgb(LINE))
                .child(
                    h_flex().gap_3().child(select_page).child(
                        div()
                            .text_color(rgb(MUTED))
                            .text_size(px(13.))
                            .child(format!(
                                "{}-{} / {} {}",
                                u64::from(start) + 1,
                                end,
                                page.total,
                                label("count")
                            )),
                    ),
                )
                .child(self.page_controls(page.total, end, cx));
            return panel
                .when(self.in_trash(), |panel| panel.child(self.trash_actions(cx)))
                .child(list)
                .child(pager);
        }
        let (title, hint) = if self.unavailable {
            ("unavailable", None)
        } else if self.search_failed {
            ("search-error", None)
        } else if page.is_none() {
            ("searching", None)
        } else if self.query.term.is_empty() && self.in_trash() {
            ("empty-trash", None)
        } else if self.query.term.is_empty() && matches!(self.query.scope, Scope::Label(_)) {
            ("empty-label", Some("add-hint"))
        } else if self.query.term.is_empty() {
            ("empty", Some("start"))
        } else {
            ("none", Some("retry"))
        };
        panel
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                div()
                    .text_color(rgb(ACCENT))
                    .text_size(px(36.))
                    .child(if self.in_trash() {
                        IconName::Trash
                    } else {
                        IconName::BookOpen
                    }),
            )
            .child(div().font_weight(FontWeight::SEMIBOLD).child(label(title)))
            .when_some(hint, |panel, hint| panel.child(caption(hint)))
    }
}

impl SearchField {
    fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Title => ("title", "search-title"),
            Self::Author => ("author", "search-author"),
            Self::Container => ("publication", "search-container"),
            Self::Year => ("year", "search-year"),
            Self::Doi => ("DOI", "search-doi"),
            Self::Pmid => ("PMID", "search-pmid"),
            Self::Abstract => ("abstract", "search-abstract"),
            Self::Tag => ("tag", "search-tag"),
            Self::CitationKey => ("key", "search-key"),
        }
    }
}

impl Render for LibraryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let narrow = Self::narrow(window);
        v_flex()
            .size_full()
            .capture_key_down(cx.listener(Self::shortcut))
            .text_color(rgb(INK))
            .text_size(px(15.))
            .bg(rgb(0xf5f8fa))
            .child(header(self, narrow, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .when(self.in_trash() || !narrow || !self.show_editor, |body| {
                        body.child(self.sidebar(cx))
                    })
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .p_6()
                            .gap_5()
                            .child(self.tools(cx))
                            .child(self.list(cx)),
                    )
                    .when(!self.in_trash() && (!narrow || self.show_editor), |body| {
                        body.child(self.editor(cx))
                    }),
            )
    }
}
