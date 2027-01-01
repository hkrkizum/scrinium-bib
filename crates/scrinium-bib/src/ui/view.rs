//! GPUI presentation. Rendering reads the last accepted page, never the store.

mod advanced;
mod grid;
mod metadata;
mod preview;
pub(crate) mod shortcuts;
mod sidebar;
use crate::ui::sort;

use crate::ui::theme::rgb;
use gpui::{App, Context, Div, Entity, FontWeight, Window, div, prelude::*, px, uniform_list};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, Textarea},
        menu::{DropdownMenu as _, PopupMenuItem},
        select::Select,
        v_flex,
    },
};
use reference_application::PdfFilter;

use crate::ui::{
    AuthorFields, AuthorInputs, Editor, LibraryView, TextField,
    inspector::Section,
    label, pagination,
    worker::{Scope, SearchField},
};

use crate::ui::theme::{ACCENT, ERROR, HOVER, INK, LINE, MUTED, TINT};
const PAPER: u32 = 0xffffff;
const COMPACT_TOOLBAR: f32 = 930.;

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

// Keep library actions and their results visible even when another tab hides
// the list. Observe them separately so a status update need not rebuild tabs.
enum WorkspaceBar {
    Navigation(Entity<LibraryView>),
    Status(Entity<LibraryView>),
}

impl Render for WorkspaceBar {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self {
            Self::Navigation(view) => {
                view.update(cx, |library, cx| header(library, w, cx).into_any_element())
            }
            Self::Status(view) => {
                view.update(cx, |library, cx| library.status_bar(cx).into_any_element())
            }
        }
    }
}

pub(super) fn workspace_bars(library: &Entity<LibraryView>, cx: &mut App) -> super::dock::Bars {
    let primary_focus = library.read(cx).keyboard_scope.clone();
    let mut bar = |build: fn(Entity<LibraryView>) -> WorkspaceBar| {
        cx.new(|cx| {
            cx.observe(library, |_, _, cx| cx.notify()).detach();
            build(library.clone())
        })
    };
    super::dock::Bars {
        primary_focus,
        navigation: bar(WorkspaceBar::Navigation).into(),
        status: bar(WorkspaceBar::Status).into(),
    }
}

fn header(
    view: &LibraryView,
    window: &Window,
    cx: &Context<LibraryView>,
) -> impl IntoElement + use<> {
    let width = window.viewport_size().width;
    let narrow = width < px(super::NARROW_WIDTH);
    let compact = width < px(COMPACT_TOOLBAR);
    let icons = width < px(670.);
    let separator = || div().w(px(1.)).h(px(22.)).flex_shrink_0().bg(rgb(LINE));
    h_flex()
        .id("main-toolbar")
        .role(gpui::Role::Toolbar)
        .aria_label(label("toolbar-main"))
        .w_full()
        .flex_shrink_0()
        .px_4()
        .text_size(px(f32::from(view.prefs.app.font_size)))
        .text_color(rgb(INK))
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.cancel_chord(cx);
                crate::ui::backups::activity()
            }),
        )
        .map(|bar| {
            if compact {
                bar.h(px(40.)).gap_1()
            } else {
                bar.h(px(64.)).gap_3()
            }
        })
        .bg(rgb(PAPER))
        .border_b_1()
        .border_color(rgb(LINE))
        .when(!compact, |bar| {
            bar.child(
                gpui::img(crate::ui::brand_image())
                    .size(px(34.))
                    .flex_shrink_0(),
            )
        })
        .when(!narrow, |bar| {
            bar.child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(21.))
                    .child("Scrinium"),
            )
        })
        .when(!compact, |bar| bar.child(separator()))
        .child(
            h_flex()
                .gap_1()
                .child(view.library_menu(icons, cx))
                .child(
                    Button::new("import-open")
                        .ghost()
                        .small()
                        .icon(IconName::FolderOpen)
                        .when(!compact, |b| b.label(label("import-open")))
                        .tooltip(label("import-open"))
                        .accessibility_label(label("import-open"))
                        .disabled(view.unavailable || view.editor.saving)
                        .on_click(cx.listener(|this, _, window, cx| {
                            crate::ui::imports::open_import(this.database.clone(), window, cx)
                        })),
                )
                .child(
                    Button::new("backup-open")
                        .ghost()
                        .small()
                        .icon(IconName::HardDrive)
                        .when(!narrow, |button| {
                            button.label(crate::i18n::file_text("backup"))
                        })
                        .tooltip(crate::i18n::file_text("backup-title"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            crate::ui::files::open_backup(this.database.clone(), cx)
                        })),
                ),
        )
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .justify_center()
                .child(view.project_menu(window, icons, cx)),
        )
        .child(
            h_flex()
                .gap_1()
                .when(!view.query.in_trash(), |bar| {
                    bar.child(view.style_menu(None, icons, cx))
                })
                .child(
                    Button::new("styles-header")
                        .small()
                        .ghost()
                        .icon(IconName::BookMarked)
                        .when(!compact, |b| b.label(label("styles-header")))
                        .tooltip(label("styles-header"))
                        .accessibility_label(label("styles-header"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.open_style_manager(window, cx)),
                        ),
                ),
        )
        .when(!compact, |bar| bar.child(separator()))
        .child(
            h_flex()
                .gap_1()
                .child(shortcuts::button(view, true, cx))
                .child(
                    Button::new("prefs-heading")
                        .small()
                        .ghost()
                        .icon(IconName::Settings)
                        .when(!narrow, |b| b.label(label("prefs-heading")))
                        .tooltip(label("prefs-heading"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.open_settings(window, cx)),
                        ),
                )
                .child(shortcuts::button(view, false, cx)),
        )
}

impl LibraryView {
    fn library_menu(&self, icons: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let owner = cx.entity();
        Button::new("library-tools")
            .small()
            .ghost()
            .icon(IconName::Library)
            .when(!icons, |b| b.label(label("toolbar-library")))
            .accessibility_label(label("toolbar-library"))
            .tooltip(self.database.to_string_lossy().into_owned())
            .dropdown_caret(!icons)
            .dropdown_menu(move |menu, _, cx| {
                let view = owner.read(cx);
                let manager = owner.clone();
                let duplicates = owner.clone();
                let index = owner.clone();
                menu.min_w(px(194.))
                    .item(
                        PopupMenuItem::new(label("library-manager"))
                            .icon(IconName::HardDrive)
                            .on_click(move |_, window, cx| {
                                manager.update(cx, |this, cx| {
                                    this.request_leave(
                                        crate::ui::unsaved::Leave::Switch,
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new(label("duplicates"))
                            .icon(IconName::CopyCheck)
                            .disabled(
                                view.unavailable
                                    || view.editor.saving
                                    || view.classification.busy(),
                            )
                            .on_click(move |_, window, cx| {
                                duplicates.update(cx, |this, cx| {
                                    if !this.unavailable
                                        && !this.editor.saving
                                        && !this.classification.busy()
                                    {
                                        this.open_duplicates(window, cx);
                                    }
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new(label("library-index-verify"))
                            .icon(IconName::Search)
                            .disabled(!view.can_verify_index())
                            .on_click(move |_, window, cx| {
                                index.update(cx, |this, cx| this.verify_index(window, cx));
                            }),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(label("licenses"))
                            .icon(IconName::BookOpen)
                            .on_click(|_, window, cx| crate::ui::licenses::open(window, cx)),
                    )
            })
    }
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
    fn editor_group(
        &self,
        group: Section,
        count: Option<usize>,
        cx: &Context<Self>,
        content: impl FnOnce() -> Div,
    ) -> Div {
        let closed = self.editor.collapsed.contains(&group);
        let mut title = label(group.key()).to_owned();
        if let Some(n) = count {
            title.push_str(&format!("  ({n})"));
        }
        v_flex()
            .gap_2()
            .flex_none()
            .min_w_0()
            .child(
                preview::section_button(group, title, closed)
                    .disabled(self.editor.saving)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let collapsed = &mut this.editor.collapsed;
                        if !collapsed.remove(&group) {
                            collapsed.insert(group);
                        }
                        cx.notify();
                    })),
            )
            .when(!closed, |d| d.child(content()))
    }

    fn authors(&self, cx: &Context<Self>) -> Div {
        let editor = &self.editor;
        let header = h_flex().justify_end().child(
            Button::new("add-author")
                .small()
                .ghost()
                .icon(IconName::Plus)
                .label(label("add-author"))
                .disabled(editor.saving)
                .on_click(cx.listener(|this, _, window, cx| {
                    let mut row = AuthorFields::new(None);
                    row.open(window, cx);
                    if let Some(AuthorInputs::Person(family, _)) = &row.inputs {
                        family.input.update(cx, |field, cx| field.focus(window, cx));
                    }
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
                    choice(name, row.draft.organization == group)
                        .disabled(editor.saving)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(row) = this.editor.authors.get_mut(index)
                                && row.draft.organization != group
                            {
                                row.close(cx);
                                row.draft.organization = group;
                                row.open(window, cx);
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
                                        this.editor.metadata.relink(&order);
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
                                this.editor.metadata.relink(&order);
                                this.editor.authors.remove(index);
                                cx.notify();
                            }
                        })),
                );
            let fields = match &row.inputs {
                None => h_flex(),
                Some(AuthorInputs::Group(group)) => {
                    h_flex().child(editor.input("organization", group))
                }
                Some(AuthorInputs::Person(family, given)) => h_flex()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(editor.input("family", family)),
                    )
                    .child(div().flex_1().min_w_0().child(editor.input("given", given))),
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
        let kind = v_flex().gap_1().flex_none().child(caption("type")).child(
            Select::new(&editor.picker)
                .accessibility_label(label("type"))
                .search_placeholder(label("type-search"))
                .highlight_matches(true)
                .menu_max_h(px(290.))
                .disabled(editor.saving),
        );
        let key_label = if editing { "key-fixed" } else { "key-required" };
        let key = v_flex()
            .gap_1()
            .min_w_0()
            .flex_1()
            .child(caption(key_label))
            .child(editor.input(key_label, &editor.key));
        let actions = h_flex()
            .gap_3()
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
            )
            .child(
                Button::new("clear")
                    .outline()
                    .label(label(if editing { "cancel" } else { "clear" }))
                    .disabled(editor.saving)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.cancel_edit(window, cx);
                    })),
            );
        let fold_label =
            if editor.collapsed.is_empty() && !self.editor_settings.layout(editor.kind).collapsed {
                "fold-all"
            } else {
                "unfold-all"
            };
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                h_flex()
                    .flex_none()
                    .px_4()
                    .pt_3()
                    .justify_between()
                    .when(!editing, |bar| bar.child(heading("register")))
                    .child(caption("required"))
                    .child(
                        Button::new("fold-toggle")
                            .small()
                            .ghost()
                            .label(label(fold_label))
                            .disabled(editor.saving)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.toggle_all(window, cx)),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .id(if editing { "edit-form" } else { "form" })
                    .overflow_y_scroll()
                    .flex_1()
                    .min_h_0()
                    .p_4()
                    .gap_3()
                    .when(editing, |form| form.children(self.attachment_widget()))
                    .child(self.editor_group(Section::Basic, None, cx, || {
                        v_flex()
                            .gap_2()
                            .child(kind)
                            .child(editor.field("title-required", &editor.title).flex_none())
                            .child(
                                h_flex().gap_3().child(key).child(
                                    editor.field("year", &editor.year).flex_none().w(px(102.)),
                                ),
                            )
                            .when_some(
                                if let Some(edit) = &self.editing {
                                    edit.original
                                        .citation_key
                                        .public_id()
                                        .map(|id| ("quarto-alias", id.to_owned()))
                                } else {
                                    editor.key_preview(cx, &self.prefs.library.key_template)
                                },
                                |v, (hint, key)| v.child(caption(hint).child(format!("  {key}"))),
                            )
                    }))
                    .child(self.editor_group(
                        Section::Authors,
                        (editor.authors.len() > 1).then_some(editor.authors.len()),
                        cx,
                        || self.authors(cx),
                    ))
                    .child(self.editor_group(Section::Source, None, cx, || {
                        v_flex()
                            .gap_2()
                            .child(editor.field("container", &editor.container).flex_none())
                            .child(
                                h_flex()
                                    .flex_none()
                                    .gap_3()
                                    .child(editor.field("DOI", &editor.doi))
                                    .child(
                                        editor.field("PMID", &editor.pmid).flex_none().w(px(124.)),
                                    ),
                            )
                    }))
                    .child(self.editor_group(Section::Abstract, None, cx, || {
                        div().child(
                            Textarea::new(&editor.abstract_text)
                                .h(px(94.))
                                .aria_label(label("abstract"))
                                .disabled(editor.saving),
                        )
                    }))
                    .child(self.extended_fields(cx)),
            )
            .child(
                v_flex()
                    .px_4()
                    .pb_4()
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
            .w(px(102.))
            .label(label(selected.labels().0))
            .accessibility_label(label("search-field"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.min_w(px(176.)).label(label("search-contains"));
                for field in [
                    SearchField::Advanced,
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

    fn pdf_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let selected = self.query.pdf;
        let name = |filter| {
            label(match filter {
                PdfFilter::All => "pdf-all",
                PdfFilter::With => "pdf-with",
                PdfFilter::Without => "pdf-without",
            })
        };
        let view = cx.entity();
        Button::new("pdf-filter")
            .small()
            .map(|button| {
                if selected == PdfFilter::All {
                    button.outline()
                } else {
                    button.primary()
                }
            })
            .label(name(selected))
            .accessibility_label(label("pdf-filter"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.min_w(px(152.)).label(label("pdf-filter"));
                for filter in [PdfFilter::All, PdfFilter::With, PdfFilter::Without] {
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name(filter))
                            .checked(filter == selected)
                            .on_click(move |_, _, cx| {
                                view.update(cx, |this, cx| {
                                    if this.query.pdf != filter {
                                        this.query.pdf = filter;
                                        this.load(0, cx);
                                    }
                                })
                            }),
                    );
                }
                menu
            })
    }

    fn tools(&self, compact: bool, cx: &Context<Self>) -> Div {
        let scope = self
            .classification
            .labels
            .iter()
            .find(|item| Scope::Label(item.id) == self.query.scope);
        let count = self.results.picks.ids().len();
        v_flex()
            .map(|tools| {
                if compact {
                    tools.gap_2()
                } else {
                    tools.gap_5()
                }
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(20.))
                            .child(scope.map(|item| item.name.clone()).unwrap_or_else(|| {
                                label(if self.query.in_trash() {
                                    "trash"
                                } else {
                                    "library"
                                })
                                .to_owned()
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
                                .child(format!("{} {}", page.total(), label("count"))),
                        )
                    })
                    .when(self.results.reordering, |row| row.child(caption("sorting")))
                    .when(count > 0, |bar| {
                        bar.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(12.))
                                .text_color(rgb(ACCENT))
                                .child(format!("{count} {}", label("selected"))),
                        )
                    })
                    .child(div().flex_1().min_w_0())
                    .child(self.pdf_menu(cx)),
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
                            .when(!compact, |b| b.label(label("search")))
                            .when(compact, |b| {
                                b.icon(IconName::Search)
                                    .tooltip(label("search"))
                                    .accessibility_label(label("search"))
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.search(cx))),
                    )
                    .child(
                        Button::new("detailed-search")
                            .outline()
                            .when(!compact, |b| b.label(label("detailed-search")))
                            .when(compact, |b| {
                                b.icon(IconName::Settings)
                                    .tooltip(label("detailed-search"))
                                    .accessibility_label(label("detailed-search"))
                            })
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_search(window, cx)),
                            ),
                    ),
            )
    }

    fn trash_actions(&self, cx: &Context<Self>) -> Div {
        let panel = &self.classification;
        let count = panel.selection.checked.len();
        let disabled =
            count == 0 || panel.busy() || self.unavailable || self.results.current().is_none();
        let bar = h_flex()
            .flex_wrap()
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

    fn page_controls(&self, cx: &Context<Self>) -> Div {
        let page = &self.results;
        let paged = page.paged;
        let target = self.page_target(cx);
        let total = page.total();
        let position = if paged {
            format!(
                "{} / {}",
                pagination::page_number(self.query.offset),
                pagination::page_count(total)
            )
        } else {
            format!(
                "{}-{} / {}",
                page.visible.start + 1,
                page.visible.end,
                total
            )
        };
        h_flex()
            .gap_1()
            .flex_shrink_0()
            .px_2()
            .py_1()
            .border_t_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .flex_1()
                    .text_size(px(13.))
                    .text_color(rgb(MUTED))
                    .child(position),
            )
            .when(paged, |d| {
                d.child(
                    Button::new("prev")
                        .small()
                        .ghost()
                        .icon(IconName::ChevronLeft)
                        .tooltip(label("prev"))
                        .disabled(self.query.offset == 0)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reveal(
                                this.query.offset.saturating_sub(this.query.limit) as usize,
                                gpui::ScrollStrategy::Top,
                                cx,
                            );
                        })),
                )
            })
            .child(
                div().w(px(88.)).child(
                    Input::new(&self.page_input)
                        .small()
                        .aria_label(label(crate::ui::table::jump_hint(paged))),
                ),
            )
            .child(
                Button::new("jump")
                    .small()
                    .outline()
                    .label(label("jump"))
                    .disabled(target.is_none())
                    .on_click(cx.listener(|this, _, _, cx| this.jump_to_page(cx))),
            )
            .when(paged, |d| {
                d.child(
                    Button::new("next")
                        .small()
                        .ghost()
                        .icon(IconName::ChevronRight)
                        .tooltip(label("next"))
                        .disabled(
                            self.query.offset.saturating_add(self.query.limit) as u64 >= total,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reveal(
                                this.query.offset.saturating_add(this.query.limit) as usize,
                                gpui::ScrollStrategy::Top,
                                cx,
                            );
                        })),
                )
            })
    }

    fn list(&self, window: &Window, cx: &Context<Self>) -> Div {
        let panel = v_flex()
            .flex_1()
            .min_h_0()
            .bg(rgb(PAPER))
            .border_1()
            .border_color(rgb(LINE))
            .rounded_lg()
            .overflow_hidden();
        let page = self.results.current();
        let sorting = self.results.reordering && !self.results.ids.is_empty();
        let panel = panel
            .when(
                self.query.in_trash() && (sorting || page.is_some_and(|p| !p.ids.is_empty())),
                |p| p.child(self.trash_actions(cx)),
            )
            .when(!self.unavailable, |p| {
                p.child(self.modes(cx))
                    .when(self.layout.open, |p| p.child(self.settings(window, cx)))
            });
        if let Some(page) = page
            && !page.ids.is_empty()
        {
            let base = if page.paged {
                self.query.offset as usize
            } else {
                0
            };
            let length = if page.paged {
                (page.ids.len().saturating_sub(base)).min(self.query.limit as usize)
            } else {
                page.ids.len()
            };
            let list = uniform_list(
                ("works", self.query.generation),
                length,
                cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                    // GPUI also asks for item zero for measurement before painting the viewport.
                    if range.start > 0 || range.len() > 1 || length == 1 {
                        let visible = (range.start + base)..(range.end + base);
                        if this
                            .results
                            .move_viewport(visible, &mut this.classification.selection)
                        {
                            this.fetch_visible(cx);
                            // The footer has already been rendered for this
                            // frame. A short list may have no more row replies.
                            cx.on_next_frame(window, |_, _, cx| cx.notify());
                        }
                    }
                    range
                        .map(|i| this.grid_row(i + base, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.list_scroll)
            .flex_1()
            .w_full()
            .min_h_0();
            return panel
                .child(self.grid_scroller(list.into_any_element(), cx))
                .child(self.page_controls(cx));
        }
        // Keep heading hit targets in place for successive Shift-clicks while
        // the index is being reordered. Do not expose rows from the old order.
        if sorting {
            return panel.child(self.grid_scroller(div().flex_1().into_any_element(), cx));
        }
        let (title, hint) = if self.unavailable {
            (
                if self.search_error == Some(crate::services::worker::Failure::Busy) {
                    "database-open-busy"
                } else {
                    "unavailable"
                },
                None,
            )
        } else if self.search_error.is_some()
            && self.query.field == SearchField::Advanced
            && !self.query.term.is_empty()
            && !crate::services::operations::query::valid(&self.query.term)
        {
            ("query-invalid", Some("query-correct"))
        } else if let Some(error) = self.search_error {
            (error.message("search-error"), None)
        } else if page.is_none() {
            ("searching", None)
        } else if self.query.pdf != PdfFilter::All {
            ("none", Some("pdf-filter-empty"))
        } else if self.query.term.is_empty() && self.query.in_trash() {
            ("empty-trash", None)
        } else if self.query.term.is_empty() && matches!(self.query.scope, Scope::Label(_)) {
            ("empty-label", Some("add-hint"))
        } else if self.query.term.is_empty() {
            ("empty", Some("start"))
        } else {
            ("none", Some("retry"))
        };
        let message = v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .child(div().text_color(rgb(ACCENT)).text_size(px(36.)).child(
                if self.query.in_trash() {
                    IconName::Trash
                } else {
                    IconName::BookOpen
                },
            ))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(label(title)))
            .when_some(hint, |panel, hint| panel.child(caption(hint)));
        panel.child(message)
    }
}

/// Localized caption and input hint for a search field.
pub(super) trait SearchLabels {
    fn labels(self) -> (&'static str, &'static str);
}

impl SearchLabels for SearchField {
    fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Advanced => ("advanced", "advanced-hint"),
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
        use crate::ui::layout::Side;
        self.editor.sync_author_inputs(window, cx);
        let width = self.available_width(window);
        self.layout.fit_group(f32::from(width));
        let show_list = self.list_visible(window);
        let compact = width < px(COMPACT_TOOLBAR);
        self.track_resize(v_flex(), cx)
            .size_full()
            .min_w_0()
            .overflow_hidden()
            .track_focus(&self.keyboard_scope)
            .capture_key_down(cx.listener(Self::shortcut))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.cancel_chord(cx);
                    crate::ui::backups::activity()
                }),
            )
            .on_scroll(|_, _, _| crate::ui::backups::activity())
            .text_color(rgb(INK))
            .text_size(px(f32::from(self.prefs.app.font_size)))
            .bg(rgb(0xf5f8fa))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .min_w_0()
                    .w_full()
                    .child(self.sidebar(window, cx))
                    .when(show_list, |body| {
                        body.when(self.sidebar_visible(window), |body| {
                            body.child(self.divider(Side::Left, cx))
                        })
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .map(|col| {
                                    if compact {
                                        col.p_2().gap_2()
                                    } else {
                                        col.p_6().gap_3()
                                    }
                                })
                                .child(self.tools(compact, cx))
                                .child(self.list(window, cx)),
                        )
                        .when(self.inspector_visible(window), |body| {
                            body.child(self.divider(Side::Right, cx))
                        })
                    })
                    .when(!self.query.in_trash(), |body| {
                        body.child(self.right_panel(window, cx))
                    }),
            )
    }
}
