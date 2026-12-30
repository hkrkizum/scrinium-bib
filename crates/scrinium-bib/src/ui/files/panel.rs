//! Inline PDF controls for one saved reference in the detail pane.

use std::path::PathBuf;

use crate::ui::theme::rgb;
use gpui::{
    Context, Div, Entity, EventEmitter, ExternalPaths, FontWeight, PathPromptOptions, Window, div,
    prelude::*, px,
};
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    spinner::Spinner,
    v_flex,
};
use reference_domain::ReferenceId;
use reference_storage::{Attachment, AttachmentRole};

use crate::ui::files::{
    Action, can_open, default_role, mode_name, open_files, role_name, run_configured, text,
};

fn pasted_path(value: &str) -> Option<PathBuf> {
    let value = value.trim();
    let path = ['"', '\'']
        .into_iter()
        .find_map(|quote| value.strip_prefix(quote)?.strip_suffix(quote))
        .unwrap_or(value);
    let path = PathBuf::from(path);
    (path.is_absolute() && !value.chars().any(char::is_control)).then_some(path)
}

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
    manual: Option<Entity<InputState>>,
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
            manual: None,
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
        let task = cx.background_spawn(async move {
            // A panel can outlive a settings dialog. Read the library rule at
            // submission, including for a drop or a manually pasted path.
            let settings = if matches!(action, Action::AttachPdf(_)) {
                crate::config::library(&db)?
            } else {
                crate::config::LibraryConfig::default()
            };
            run_configured(&db, Some(id), action, &settings)
        });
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
                        if writing.is_some() {
                            this.manual = None;
                        }
                        if let Some(items) = outcome.items {
                            this.items = items;
                        }
                        if let Some((path, external)) = outcome.open {
                            if external {
                                cx.open_with_system(&path);
                            } else {
                                crate::ui::viewer::open_pdf(path, cx);
                            }
                        }
                    }
                    Err(error) if error.is_busy() => {
                        this.error = Some(crate::ui::label("database-busy"))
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

    fn submit_path(&mut self, cx: &mut Context<Self>) {
        let Some(field) = &self.manual else { return };
        if self.busy || field.read(cx).is_composing() {
            return;
        }
        if let Some(path) = pasted_path(&field.read(cx).value()) {
            self.start(Action::AttachPdf(path), cx);
        } else {
            self.error = Some(text("panel-path-hint"));
            cx.notify();
        }
    }

    fn manual_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(text("panel-path-hint")));
        cx.subscribe(&field, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.submit_path(cx);
            }
        })
        .detach();
        field.update(cx, |input, cx| input.focus(window, cx));
        self.manual = Some(field);
    }

    fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        cx.spawn_in(window, async move |view, cx| {
            let answer = pending.await;
            // A dismissed panel can no longer confirm a file choice.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match answer {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.start(Action::AttachPdf(path), cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => this.manual_path(window, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn row(&self, file: &Attachment, cx: &Context<Self>) -> Div {
        let id = file.id;
        let tooltip = if file.name == file.original_name {
            file.name.clone()
        } else {
            format!(
                "{}\n{} {}",
                file.name,
                crate::ui::label("panel-original"),
                file.original_name
            )
        };
        h_flex()
            .gap_2()
            .min_w_0()
            .child(
                div()
                    .text_color(rgb(0x566976))
                    .child(text(role_name(file.role))),
            )
            .child(
                div()
                    .text_color(rgb(0x566976))
                    .child(text(mode_name(file.mode))),
            )
            .child(div().flex_1().min_w_0().truncate().child(file.name.clone()))
            .when(file.missing, |row| {
                row.child(
                    div()
                        .text_color(rgb(crate::ui::theme::ERROR))
                        .child(text("missing")),
                )
            })
            .when(!file.missing, |row| {
                row.child(
                    Button::new(("detail-open", id as u64))
                        .small()
                        .outline()
                        .label(text("open"))
                        .tooltip(tooltip)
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
            "panel-rule-main"
        } else {
            "panel-rule-supplement"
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
                    .when(self.manual.is_none(), |row| {
                        row.child(
                            Button::new("detail-add")
                                .small()
                                .outline()
                                .label(text("panel-add"))
                                .disabled(self.busy)
                                .tooltip(crate::ui::label(hint))
                                .on_click(cx.listener(|this, _, window, cx| this.pick(window, cx))),
                        )
                    })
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
            .when_some(self.manual.as_ref(), |panel, field| {
                panel
                    .child(
                        div()
                            .text_color(rgb(0x566976))
                            .child(text("panel-no-picker")),
                    )
                    .child(
                        Input::new(field)
                            .small()
                            .aria_label(text("panel-path-hint"))
                            .disabled(self.busy),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .justify_end()
                            .child(
                                Button::new("attach-path")
                                    .small()
                                    .primary()
                                    .label(text("panel-add"))
                                    .tooltip(crate::ui::label(hint))
                                    .disabled(self.busy)
                                    .on_click(cx.listener(|this, _, _, cx| this.submit_path(cx))),
                            )
                            .child(
                                Button::new("cancel-path")
                                    .small()
                                    .outline()
                                    .label(crate::ui::label("cancel"))
                                    .disabled(self.busy)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.manual = None;
                                        this.error = None;
                                        cx.notify();
                                    })),
                            ),
                    )
            })
            .when(
                self.manual.is_none()
                    && self.items.is_empty()
                    && self.error.is_none()
                    && !self.busy,
                |panel| panel.child(div().text_color(rgb(0x566976)).child(text("panel-drop"))),
            )
            .when_some(self.error, |panel, message| {
                panel.child(
                    div()
                        .text_color(rgb(crate::ui::theme::ERROR))
                        .child(message),
                )
            })
            .children(self.items.iter().map(|file| self.row(file, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_file_is_one_absolute_path_with_optional_shell_quotes() {
        let value = std::env::temp_dir()
            .join("Research Files")
            .join("Article.PDF");
        for quote in ["", "'", "\""] {
            let input = format!(" {quote}{}{quote} ", value.display());
            assert_eq!(pasted_path(&input).as_ref(), Some(&value));
        }
        assert!(pasted_path("   ").is_none());
        assert!(pasted_path("local.pdf").is_none());
        assert!(pasted_path(&format!("{}\n{}", value.display(), value.display())).is_none());
        assert!(pasted_path("https://example.test/file.pdf").is_none());
    }
}
