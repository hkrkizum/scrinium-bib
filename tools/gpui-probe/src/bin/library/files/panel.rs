//! Inline PDF controls for one saved reference in the detail pane.

use std::path::PathBuf;

use gpui::{
    Context, Div, EventEmitter, ExternalPaths, FontWeight, PathPromptOptions, Window, div,
    prelude::*, px, rgb,
};
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    spinner::Spinner,
    v_flex,
};
use reference_domain::ReferenceId;
use reference_storage::{Attachment, AttachmentRole};

use crate::files::{Action, can_open, default_role, open_files, role_name, run, text};

/// Keep the library open for the copy and refresh the table after success.
pub(crate) enum AttachmentsChanged {
    Started,
    Finished(bool),
}

/// Cached attachment list pinned to the original work across selection changes.
pub(crate) struct AttachmentPanel {
    database: PathBuf,
    id: ReferenceId,
    items: Vec<Attachment>,
    busy: bool,
    error: Option<&'static str>,
}

impl EventEmitter<AttachmentsChanged> for AttachmentPanel {}

impl AttachmentPanel {
    /// Request the initial list without blocking the window or its first render.
    pub(crate) fn new(database: PathBuf, id: ReferenceId, cx: &mut Context<Self>) -> Self {
        let mut panel = Self {
            database,
            id,
            items: Vec::new(),
            busy: false,
            error: None,
        };
        panel.start(Action::Load, cx);
        panel
    }

    fn start(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        let db = self.database.clone();
        let id = self.id;
        // A completed write still needs to notify the table after a row switch.
        let writing = matches!(action, Action::AttachPdf(_)).then(|| cx.entity());
        if writing.is_some() {
            cx.emit(AttachmentsChanged::Started);
        }
        let task = cx.background_spawn(async move { run(&db, Some(id), action) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            // Ignore completed reads for panels that have already been dismissed.
            let _ = view.update(cx, |this, cx| {
                this.busy = false;
                if writing.is_some() {
                    cx.emit(AttachmentsChanged::Finished(result.is_ok()));
                }
                match result {
                    Ok(outcome) => {
                        if let Some(items) = outcome.items {
                            this.items = items;
                        }
                        if let Some((path, _)) = outcome.open {
                            crate::viewer::open_pdf(path, cx);
                        }
                    }
                    Err(_) => {
                        this.error = Some(text(if writing.is_some() {
                            "panel-add-failed"
                        } else {
                            "failed"
                        }))
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn pick(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        let pending = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(text("add").into()),
        });
        cx.spawn(async move |view, cx| {
            let answer = pending.await;
            // A dismissed panel can no longer confirm a file choice.
            let _ = view.update(cx, |this, cx| {
                this.busy = false;
                match answer {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.start(Action::AttachPdf(path), cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => this.error = Some(text("picker-failed")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn row(&self, file: &Attachment, cx: &Context<Self>) -> Div {
        let id = file.id;
        h_flex()
            .gap_2()
            .min_w_0()
            .child(
                div()
                    .text_color(rgb(0x566976))
                    .child(text(role_name(file.role))),
            )
            .child(div().flex_1().min_w_0().truncate().child(file.name.clone()))
            .when(file.missing, |row| {
                row.child(div().text_color(rgb(0xa23423)).child(text("missing")))
            })
            .when(!file.missing, |row| {
                row.child(
                    Button::new(("detail-open", id as u64))
                        .small()
                        .outline()
                        .label(text("open"))
                        .tooltip(file.name.clone())
                        .disabled(self.busy || !can_open(file))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.start(Action::Open(id, false), cx)
                        })),
                )
            })
    }
}

impl Render for AttachmentPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hint = if default_role(&self.items) == AttachmentRole::Main {
            "panel-main"
        } else {
            "panel-supplement"
        };
        v_flex()
            .id("attachment-target")
            .bg(rgb(0xf5f8fa))
            .rounded_md()
            .p_2()
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if this.busy {
                    return;
                }
                if let [path] = paths.paths() {
                    this.start(Action::AttachPdf(path.clone()), cx);
                } else {
                    this.error = Some(text("panel-one"));
                    cx.notify();
                }
            }))
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .gap_1()
            .text_size(px(13.))
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("PDF  {}{}", self.items.len(), text("unit"))),
                    )
                    .when(self.busy, |row| row.child(Spinner::new().small()))
                    .child(
                        Button::new("detail-add")
                            .small()
                            .outline()
                            .label(text("panel-add"))
                            .tooltip(text(hint))
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.pick(cx))),
                    )
                    .child(
                        Button::new("detail-manage")
                            .small()
                            .ghost()
                            .label(text("panel-manage"))
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                open_files(this.database.clone(), Some(this.id), cx)
                            })),
                    ),
            )
            .when(
                self.items.is_empty() && self.error.is_none() && !self.busy,
                |panel| panel.child(div().text_color(rgb(0x566976)).child(text("panel-drop"))),
            )
            .when_some(self.error, |panel, message| {
                panel.child(div().text_color(rgb(0xa23423)).child(message))
            })
            .children(self.items.iter().map(|file| self.row(file, cx)))
    }
}
