//! The attachment window is pinned to its original work, even while the
//! library selection changes. File and SQLite operations run off the UI thread.

mod audit;
mod backup;
mod panel;
mod relink;

pub(super) use self::backup::open_backup;
pub(super) use crate::ui::files::panel::{AttachmentPanel, AttachmentsChanged};

use std::path::{Path, PathBuf};

use crate::ui::theme::rgb;
use gpui::{
    App, Bounds, Context, Div, ExternalPaths, FontWeight, PathPromptOptions, PromptButton,
    PromptLevel, Window, WindowBounds, WindowOptions, div, prelude::*, px, size, uniform_list,
};
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    spinner::Spinner,
    v_flex,
};
use reference_domain::ReferenceId;
use reference_storage::{
    Attachment, AttachmentMode, AttachmentReview, AttachmentRole, BackupReport, RelinkReview,
    SqliteStore, StorageError,
};

use crate::i18n::{cleanup_warning, file_text as text};

fn role_name(role: AttachmentRole) -> &'static str {
    match role {
        AttachmentRole::Main => "main",
        AttachmentRole::Supplement => "supplement",
        AttachmentRole::Other => "other",
    }
}

fn mode_name(mode: AttachmentMode) -> &'static str {
    match mode {
        AttachmentMode::Managed => "managed",
        AttachmentMode::External => "external",
    }
}

fn can_open(file: &Attachment) -> bool {
    !file.missing
        && file
            .path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

// A single non-main attachment is unambiguous. Otherwise let the user
// choose the file in the manager unless there is exactly one main PDF.
fn preferred_pdf(items: &[Attachment]) -> Option<&Attachment> {
    let item = match items {
        [only] => only,
        _ => {
            let mut mains = items
                .iter()
                .filter(|item| item.role == AttachmentRole::Main);
            let main = mains.next()?;
            if mains.next().is_some() {
                return None;
            }
            main
        }
    };
    can_open(item).then_some(item)
}

fn pdf_target(file: &Attachment, system: bool) -> (PathBuf, bool) {
    let external = system || crate::config::app().is_ok_and(|app| app.external_viewer);
    (file.path.clone(), external)
}

/// Resolve a row shortcut off the UI thread using the normal attachment checks.
pub(super) fn row_pdf(db: &Path, id: ReferenceId) -> Option<(PathBuf, bool)> {
    // Fall back to the manager on lookup failure. It reports the precise load error.
    let items = SqliteStore::preview_attachments(db, id).ok()?;
    Some(pdf_target(preferred_pdf(&items)?, false))
}

fn default_role(items: &[Attachment]) -> AttachmentRole {
    if items.iter().any(|file| file.role == AttachmentRole::Main) {
        AttachmentRole::Supplement
    } else {
        AttachmentRole::Main
    }
}

enum Action {
    Load,
    Review,
    Audit(Option<PathBuf>),
    Repair(std::sync::Arc<reference_storage::AttachmentAudit>),
    Add(Vec<PathBuf>, AttachmentRole, AttachmentMode),
    AttachPdf(PathBuf),
    Relink(Attachment, PathBuf),
    Replace(RelinkReview),
    SavePrevious(RelinkReview, PathBuf),
    Remove(Attachment),
    Refresh(Attachment),
    Open(i64, bool),
}

fn confirmed_removal(file: &Attachment, answer: Option<usize>) -> Option<Action> {
    (answer == Some(1)).then(|| Action::Remove(file.clone()))
}

#[derive(Default)]
struct Outcome {
    items: Option<Vec<Attachment>>,
    relink: Option<RelinkReview>,
    review: Option<Vec<AttachmentReview>>,
    audit: Option<audit::Report>,
    message: String,
    open: Option<(PathBuf, bool)>,
}

fn snapshot(result: BackupReport, message: &'static str) -> Outcome {
    let message = format!(
        "{}   {} {}   {} {}   {} {}   {} {}",
        text(message),
        text("work"),
        result.works,
        text("managed"),
        result.managed,
        text("external"),
        result.external,
        text("missing"),
        result.missing
    );
    Outcome {
        message,
        ..Default::default()
    }
}

fn added_message(saved: usize, total: usize, busy: bool) -> String {
    let mut message = format!(
        "{} {}{}    {} {}{}",
        text("added"),
        saved,
        text("unit"),
        text("errors"),
        total - saved,
        text("unit")
    );
    if busy {
        message.push_str("    ");
        message.push_str(crate::ui::label("database-busy"));
    }
    message
}

#[cfg(test)]
fn run(db: &Path, work: Option<ReferenceId>, action: Action) -> Result<Outcome, StorageError> {
    run_configured(db, work, action, &Default::default())
}

fn preferred_mode(settings: &crate::config::LibraryConfig) -> AttachmentMode {
    if settings.external_pdf {
        AttachmentMode::External
    } else {
        AttachmentMode::Managed
    }
}

fn run_configured(
    db: &Path,
    work: Option<ReferenceId>,
    action: Action,
    settings: &crate::config::LibraryConfig,
) -> Result<Outcome, StorageError> {
    if let Action::Load = action {
        let id = work.ok_or(StorageError::Attachment)?;
        return Ok(Outcome {
            items: Some(SqliteStore::preview_attachments(db, id)?),
            ..Default::default()
        });
    }
    if let Action::Audit(root) = action {
        return Ok(Outcome {
            audit: Some(audit::Report::check(db, root)?),
            ..Default::default()
        });
    }
    let mut store = SqliteStore::open_existing(db)?;
    if let Action::Repair(plan) = action {
        let count = store.repair_external_links(&plan)?;
        return Ok(Outcome {
            items: work.map(|work| store.attachments(work)).transpose()?,
            message: format!("{} {count}{}", text("audit-done"), text("unit")),
            ..Default::default()
        });
    }
    if let Action::Review = action {
        return Ok(Outcome {
            review: Some(store.attachment_review()?),
            ..Default::default()
        });
    }
    let id = work.ok_or(StorageError::Attachment)?;
    let cleanup = matches!(action, Action::Relink(..) | Action::Remove(_));
    let mut message = match action {
        Action::AttachPdf(path) => {
            // The full manager may have changed the work since the picker opened.
            let mut items = store.attachments(id)?;
            let role = default_role(&items);
            items.push(store.attach_named(
                id,
                path,
                role,
                preferred_mode(settings),
                &settings.pdf_template,
            )?);
            return Ok(Outcome {
                items: Some(items),
                ..Default::default()
            });
        }
        Action::Add(paths, role, mode) => {
            let total = paths.len();
            let mut saved = 0;
            let mut busy = false;
            for path in paths {
                match store.attach_named(id, path, role, mode, &settings.pdf_template) {
                    Ok(_) => saved += 1,
                    Err(error) if error.is_busy() => {
                        // Avoid another SQLite timeout for every remaining file.
                        busy = true;
                        break;
                    }
                    // Report invalid or unreadable files in the batch counts.
                    Err(_) => {}
                }
            }
            added_message(saved, total, busy)
        }
        Action::Relink(file, _) | Action::Refresh(file) | Action::Remove(file)
            if file.work_id != id =>
        {
            return Err(StorageError::Attachment);
        }
        Action::Relink(item, path) => {
            let review = store.review_relink(&item, path)?;
            if review.requires_confirmation() {
                return Ok(Outcome {
                    relink: Some(review),
                    ..Default::default()
                });
            }
            store.relink_reviewed(&review)?;
            text("updated").to_owned()
        }
        Action::Replace(review) | Action::SavePrevious(review, _)
            if review.original().work_id != id =>
        {
            return Err(StorageError::Attachment);
        }
        Action::Replace(review) => {
            store.relink_reviewed(&review)?;
            text(if review.preserves_copy() {
                "relink-preserved"
            } else {
                "updated"
            })
            .to_owned()
        }
        Action::SavePrevious(review, path) => {
            store.save_previous_pdf(&review, &path)?;
            text("relink-saved").to_owned()
        }
        Action::Refresh(item) => {
            store.refresh_if_unchanged(&item)?;
            text("checked").to_owned()
        }
        Action::Remove(file) => {
            store.remove_attachment(&file)?;
            text("removed").to_owned()
        }
        Action::Open(item, system) => {
            let items = store.attachments(id)?;
            let file = items
                .iter()
                .find(|file| file.id == item && can_open(file))
                .ok_or(StorageError::Attachment)?;
            return Ok(Outcome {
                open: Some(pdf_target(file, system)),
                items: Some(items),
                ..Default::default()
            });
        }
        Action::Load | Action::Review | Action::Audit(_) | Action::Repair(_) => {
            return Err(StorageError::Snapshot);
        }
    };
    if cleanup {
        let warning = cleanup_warning(store.pending_attachment_cleanup()?);
        if !warning.is_empty() {
            message.push_str("    ");
            message.push_str(&warning);
        }
    }
    Ok(Outcome {
        items: Some(store.attachments(id)?),
        message,
        ..Default::default()
    })
}

enum Picker {
    Add,
    Relink(Attachment),
    Folder,
}

struct Files {
    db: PathBuf,
    selected: Option<ReferenceId>,
    items: Vec<Attachment>,
    review: Option<Vec<AttachmentReview>>,
    audit: Option<audit::Report>,
    role: AttachmentRole,
    mode: AttachmentMode,
    message: String,
    busy: bool,
}

impl Files {
    fn start(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        let repairing = matches!(action, Action::Repair(_));
        let (progress, failure) = match action {
            Action::Audit(_) => ("audit-checking", "audit-failed"),
            Action::Repair(_) => ("audit-updating", "audit-stale"),
            Action::Review => ("reviewing", "review-failed"),
            Action::Remove(_) => ("busy", "remove-failed"),
            Action::Relink(..) | Action::Replace(_) | Action::Refresh(_) => {
                ("busy", "attachment-check-failed")
            }
            Action::SavePrevious(..) => ("busy", "relink-save-error"),
            _ => ("busy", "failed"),
        };
        self.message = text(progress).to_owned();
        let db = self.db.clone();
        let selected = self.selected;
        let task = cx.background_executor().spawn(async move {
            let settings = if matches!(action, Action::Add(..) | Action::AttachPdf(_)) {
                crate::config::library(&db)?
            } else {
                Default::default()
            };
            let changed = matches!(
                action,
                Action::Add(..)
                    | Action::AttachPdf(_)
                    | Action::Relink(..)
                    | Action::Replace(_)
                    | Action::Refresh(_)
            );
            let result = run_configured(&db, selected, action, &settings);
            if changed
                && result.is_ok()
                && let Some(id) = selected
            {
                super::schedule_index(&db, crate::services::semantic::jobs::Change::Attachment(id));
            }
            result
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            // A closed window has no recipient for the completed task.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(outcome) => {
                        this.message = outcome.message;
                        if let Some(review) = outcome.relink {
                            this.confirm_relink(review, window, cx);
                            return;
                        }
                        if repairing || outcome.audit.is_some() {
                            this.audit = outcome.audit;
                        }
                        if let Some(rows) = outcome.review {
                            this.review = Some(rows);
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
                    Err(StorageError::AttachmentHashMismatch) if failure == "remove-failed" => {
                        this.message = text("remove-changed").to_owned()
                    }
                    Err(error) if error.is_busy() => {
                        this.message = crate::ui::label("database-busy").to_owned()
                    }
                    Err(_) => this.message = text(failure).to_owned(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn pick(&mut self, picker: Picker, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let prompt = match picker {
            Picker::Add => "add",
            Picker::Relink(_) => "relink",
            Picker::Folder => "audit-folder",
        };
        let pending = cx.prompt_for_paths(PathPromptOptions {
            files: !matches!(picker, Picker::Folder),
            directories: matches!(picker, Picker::Folder),
            multiple: matches!(picker, Picker::Add),
            prompt: Some(text(prompt).into()),
        });
        self.busy = true;
        self.message = text("choose").to_owned();
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let answer = pending.await;
            // Dropping a picker with its parent window needs no follow-up.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                this.message.clear();
                cx.notify();
                let paths = match answer {
                    Ok(Ok(Some(paths))) => paths,
                    Ok(Ok(None)) => return,
                    _ => {
                        this.message = text("picker-failed").to_owned();
                        return;
                    }
                };
                let Some(first) = paths.first().cloned() else {
                    return;
                };
                let action = match picker {
                    Picker::Add => Action::Add(paths, this.role, this.mode),
                    Picker::Relink(item) => Action::Relink(item, first),
                    Picker::Folder => Action::Audit(Some(first)),
                };
                this.start(action, window, cx);
            });
        })
        .detach();
    }

    fn confirm_remove(&mut self, file: &Attachment, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let warning = match file.mode {
            AttachmentMode::Managed if !file.missing => "remove-managed",
            _ => "remove-link",
        };
        let file = file.clone();
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("{}   {}", text("remove-title"), file.name),
            Some(text(warning)),
            &[
                PromptButton::cancel(text("cancel")),
                PromptButton::new(text("remove-confirm")),
            ],
            cx,
        );
        self.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let removal = confirmed_removal(&file, answer.await.ok());
            // A dismissed prompt or a closed window is cancellation.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                if let Some(action) = removal {
                    this.start(action, window, cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn review_row(&self, row: &AttachmentReview, cx: &Context<Self>) -> Div {
        let file = &row.file;
        let id = file.id as u64;
        let work = file.work_id;
        let status = match (file.mode, file.missing) {
            (AttachmentMode::External, true) => "broken-link",
            (AttachmentMode::External, false) => "preserve",
            _ => "missing",
        };
        let path = file.path.to_string_lossy().into_owned();
        h_flex()
            .w_full()
            .h(px(72.))
            .px_2()
            .gap_2()
            .border_b_1()
            .border_color(rgb(0xdce3e8))
            .child(
                Button::new(("review-key", id))
                    .outline()
                    .small()
                    .disabled(self.busy || row.in_trash)
                    .child(
                        div()
                            .w(px(138.))
                            .truncate()
                            .child(row.citation_key.as_str().to_owned()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        open_files(this.db.clone(), Some(work), cx);
                    })),
            )
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(file.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .text_color(rgb(0x566976))
                            .child(path.clone()),
                    ),
            )
            .child(
                v_flex()
                    .flex_none()
                    .w(px(76.))
                    .text_size(px(13.))
                    .text_color(rgb(if file.missing {
                        crate::ui::theme::ERROR
                    } else {
                        crate::ui::theme::ACCENT
                    }))
                    .child(text(status))
                    .when(row.in_trash, |label| label.child(text("trash"))),
            )
            .child(
                Button::new(("copy-path", id))
                    .small()
                    .ghost()
                    .label(text("copy-path"))
                    .disabled(path.is_empty())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        crate::ui::style_clipboard::plain(path.clone(), cx);
                    })),
            )
    }

    fn review_list(&self, count: usize, cx: &Context<Self>) -> Div {
        let list = uniform_list(
            "backup-review",
            count,
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| {
                        let row = this.review.as_ref()?.get(i)?;
                        Some(this.review_row(row, cx))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .w_full()
        .flex_1()
        .min_h_0();
        v_flex()
            .w_full()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(text(if count == 0 {
                "review-empty"
            } else {
                "review-hint"
            }))
            .child(list)
    }

    fn row(&self, file: &Attachment, cx: &Context<Self>) -> Div {
        let id = file.id;
        let original = file.clone();
        let refresh = file.clone();
        let relink = file.clone();
        let mut details = format!(
            "{}  /  {}",
            text(role_name(file.role)),
            text(mode_name(file.mode))
        );
        if file.original_name != file.name {
            details.push_str(&format!("  /  {} {}", text("original"), file.original_name));
        }
        if file.missing {
            details.push_str(&format!("  /  {}", text("missing")));
        }
        h_flex()
            .gap_2()
            .p_3()
            .bg(rgb(0xffffff))
            .rounded_md()
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .gap_1()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(file.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(if file.missing {
                                crate::ui::theme::ERROR
                            } else {
                                0x566976
                            }))
                            .truncate()
                            .child(details),
                    ),
            )
            .children([("open", false), ("system", true)].map(|(label, system)| {
                Button::new((label, id as u64))
                    .small()
                    .outline()
                    .label(text(label))
                    .disabled(self.busy || !can_open(file))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start(Action::Open(id, system), window, cx)
                    }))
            }))
            .child(
                Button::new(("refresh", id as u64))
                    .small()
                    .ghost()
                    .label(text("refresh"))
                    .disabled(self.busy || file.missing)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start(Action::Refresh(refresh.clone()), window, cx)
                    })),
            )
            .child(
                Button::new(("relink", id as u64))
                    .small()
                    .ghost()
                    .label(text("relink"))
                    .disabled(self.busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick(Picker::Relink(relink.clone()), window, cx)
                    })),
            )
            .child(
                Button::new(("remove", id as u64))
                    .small()
                    .ghost()
                    .label(text("remove"))
                    .disabled(self.busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.confirm_remove(&original, window, cx)
                    })),
            )
    }
}

fn choice(key: &'static str, active: bool, disabled: bool) -> Button {
    Button::new(key)
        .label(text(key))
        .disabled(disabled)
        .small()
        .map(|button| {
            if active {
                button.primary()
            } else {
                button.ghost()
            }
        })
}

impl Render for Files {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(report) = &self.audit {
            return self.audit_panel(report, cx);
        }
        let inactive = self.busy || self.selected.is_none();
        let reviewing = self.review.is_some();
        let title = match (&self.review, self.selected) {
            (Some(rows), _) => format!("{}    {}{}", text("review"), rows.len(), text("unit")),
            (_, Some(id)) => format!("{}    {} #{}", text("attachments"), text("work"), id.0),
            _ => text("attachments").to_owned(),
        };
        let heading = h_flex()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(20.))
                    .child(title),
            )
            .child(div().flex_1())
            .when(!reviewing, |header| {
                header.child(
                    Button::new("audit")
                        .outline()
                        .small()
                        .disabled(self.busy)
                        .label(text("audit"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start(Action::Audit(None), window, cx)
                        })),
                )
            })
            .child(
                Button::new("review")
                    .outline()
                    .small()
                    .disabled(self.busy)
                    .label(text(if reviewing { "review-back" } else { "review" }))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.review.take().is_none() {
                            this.start(Action::Review, window, cx);
                        } else if this.selected.is_some() {
                            this.start(Action::Load, window, cx);
                        } else {
                            this.message.clear();
                            cx.notify();
                        }
                    })),
            )
            .child(
                Button::new("reload")
                    .outline()
                    .small()
                    .disabled(self.busy || (!reviewing && self.selected.is_none()))
                    .label(text("reload"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start(
                            if reviewing {
                                Action::Review
                            } else {
                                Action::Load
                            },
                            window,
                            cx,
                        )
                    })),
            );
        let controls = h_flex()
            .gap_1()
            .children(
                [
                    AttachmentRole::Main,
                    AttachmentRole::Supplement,
                    AttachmentRole::Other,
                ]
                .map(|role| {
                    choice(role_name(role), self.role == role, inactive).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.role = role;
                            cx.notify();
                        },
                    ))
                }),
            )
            .child(div().flex_1())
            .children(
                [AttachmentMode::Managed, AttachmentMode::External].map(|mode| {
                    choice(mode_name(mode), self.mode == mode, inactive).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.mode = mode;
                            cx.notify();
                        },
                    ))
                }),
            )
            .child(
                Button::new("add")
                    .primary()
                    .label(text("add"))
                    .disabled(inactive)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.pick(Picker::Add, window, cx)),
                    ),
            );
        let drop_zone = h_flex()
            .id("drop-pdf")
            .justify_center()
            .py_4()
            .rounded_lg()
            .bg(rgb(crate::ui::theme::TINT))
            .border_1()
            .border_color(rgb(crate::ui::theme::HANDLE))
            .text_color(rgb(crate::ui::theme::ACCENT))
            .child(text(if self.selected.is_some() {
                "drop"
            } else {
                "none"
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if this.selected.is_some() && !paths.paths().is_empty() {
                    this.start(
                        Action::Add(paths.paths().to_vec(), this.role, this.mode),
                        window,
                        cx,
                    );
                }
            }));
        let list = v_flex()
            .id("attachment-list")
            .flex_1()
            .min_h_0()
            .gap_2()
            .overflow_y_scroll()
            .when(self.items.is_empty() && !self.busy, |list| {
                list.child(div().text_color(rgb(0x566976)).child(text("empty")))
            })
            .when(!reviewing, |list| {
                list.children(self.items.iter().map(|file| self.row(file, cx)))
            });
        v_flex()
            .size_full()
            .p_5()
            .gap_3()
            .bg(rgb(0xf5f8fa))
            .text_color(rgb(0x1c303f))
            .text_size(px(14.))
            .child(heading)
            .when_some(self.review.as_ref(), |panel, rows| {
                panel.child(self.review_list(rows.len(), cx))
            })
            .when(!reviewing, |panel| {
                panel.child(controls).child(drop_zone).child(list).child(
                    div()
                        .text_color(rgb(0x566976))
                        .text_size(px(13.))
                        .child(text("hint")),
                )
            })
            .child(
                h_flex()
                    .min_h(px(22.))
                    .gap_2()
                    .text_color(rgb(crate::ui::theme::ACCENT))
                    .when(self.busy, |status| status.child(Spinner::new().small()))
                    .child(self.message.clone()),
            )
    }
}

/// Open attachments for a fixed selection or audit links without a selection.
pub(super) fn open_files(db: PathBuf, selected: Option<ReferenceId>, cx: &mut App) {
    open_for_library(db, selected, None, cx);
}

pub(super) fn open_for_library(
    db: PathBuf,
    selected: Option<ReferenceId>,
    owner: Option<gpui::WeakEntity<crate::ui::LibraryView>>,
    cx: &mut App,
) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(850.), px(580.)),
            cx,
        ))),
        window_min_size: Some(size(px(720.), px(455.))),
        ..crate::ui::window_options()
    };
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title(text("window"));
        cx.new(|cx: &mut Context<Files>| {
            let closing = cx.entity();
            window.on_window_should_close(cx, move |_, cx| !closing.read(cx).busy);
            crate::ui::dismiss::on_escape(window, cx, |this, window, _| {
                if !this.busy {
                    window.remove_window();
                }
            });
            let mode = preferred_mode(&crate::config::library(&db).unwrap_or_default());
            let mut panel = Files {
                db,
                selected,
                items: Vec::new(),
                review: None,
                audit: None,
                role: AttachmentRole::Main,
                mode,
                message: String::new(),
                busy: false,
            };
            if selected.is_some() {
                panel.start(Action::Load, window, cx);
            }
            panel
        })
    });
    if let Some(owner) = owner {
        return crate::ui::feedback::observe_window(
            owner,
            crate::policy::keymap::Action::Files,
            opening,
            cx,
        );
    }
    cx.spawn(async move |_| {
        if opening.await.is_err() {
            eprintln!("File window unavailable.");
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    #[test]
    fn picker_and_refresh_cannot_edit_a_different_or_changed_attachment() -> TestResult {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let id = seed_work(&db)?;
        let pdf = dir.path().join("paper.pdf");
        std::fs::write(&pdf, b"%PDF-1.7 version")?;
        let mut store = SqliteStore::open_existing(&db)?;
        let item = store.attach(id, &pdf, AttachmentRole::Main, AttachmentMode::Managed)?;
        std::fs::remove_file(&item.path)?;
        let item = store.attachments(id)?.remove(0);
        let relink = || Action::Relink(item.clone(), pdf.clone());
        let refresh = || Action::Refresh(item.clone());
        let wrong = Some(ReferenceId(id.0 + 1));
        assert!(run(&db, wrong, refresh()).is_err());
        assert!(run(&db, wrong, relink()).is_err());
        let changed = run(&db, Some(id), relink())?.items.ok_or("missing list")?;
        assert!(run(&db, Some(id), relink()).is_err());
        assert!(run(&db, Some(id), refresh()).is_err());
        assert_eq!(store.attachments(id)?, changed);
        Ok(())
    }

    #[test]
    fn unconfirmed_relink_does_not_replace_an_edited_managed_copy() -> TestResult {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let id = seed_work(&db)?;
        let pdf = dir.path().join("paper.pdf");
        std::fs::write(&pdf, b"%PDF-1.7 version")?;
        let mut store = SqliteStore::open_existing(&db)?;
        let item = store.attach(id, &pdf, AttachmentRole::Main, AttachmentMode::Managed)?;
        std::fs::write(&item.path, b"%PDF-1.7 edited")?;
        let outcome = run(&db, Some(id), Action::Relink(item.clone(), pdf))?;
        let review = outcome.relink.ok_or("missing warning")?;
        assert!(review.preserves_copy());
        assert!(outcome.items.is_none());
        assert_eq!(store.attachments(id)?, std::slice::from_ref(&item));
        assert_eq!(std::fs::read(&item.path)?, b"%PDF-1.7 edited");
        assert!(run(&db, None, Action::Replace(review.clone())).is_err());
        let changed = run(&db, Some(id), Action::Replace(review))?;
        assert_eq!(changed.items.ok_or("missing list")?.len(), 2);
        assert_eq!(std::fs::read(item.path)?, b"%PDF-1.7 edited");
        Ok(())
    }

    #[test]
    fn pending_cleanup_warning_includes_the_number_of_files() {
        assert!(cleanup_warning(0).is_empty());
        let warning = cleanup_warning(8);
        assert!(warning.contains(&format!("8{}", text("unit"))));
        assert!(!warning.contains("cleanup-pending"));
    }

    #[cfg(unix)]
    #[test]
    fn pending_cleanup_reports_the_commit_and_remaining_work() -> TestResult {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("db.sqlite");
        let id = seed_work(&db)?;
        let pdf = dir.path().join("one.pdf");
        std::fs::write(&pdf, b"%PDF-1.7 article")?;
        let copy = SqliteStore::open_existing(&db)?.attach(
            id,
            pdf,
            AttachmentRole::Main,
            AttachmentMode::Managed,
        )?;
        let folder = copy.path.parent().ok_or("managed folder")?.to_owned();
        let prior = std::fs::metadata(&folder)?.permissions();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555))?;
        let result = run(&db, Some(id), Action::Remove(copy));
        std::fs::set_permissions(&folder, prior)?;
        let outcome = result?;
        assert!(outcome.message.contains(text("removed")));
        assert!(outcome.message.contains(&cleanup_warning(1)));
        assert!(outcome.items.is_some_and(|items| items.is_empty()));
        Ok(())
    }

    #[test]
    fn partial_pdf_batch_keeps_counts_and_explains_a_locked_database() {
        let ordinary = added_message(2, 3, false);
        assert_eq!(
            ordinary,
            format!(
                "{} 2{}    {} 1{}",
                text("added"),
                text("unit"),
                text("errors"),
                text("unit")
            )
        );
        let blocked = added_message(2, 3, true);
        assert!(blocked.contains(&ordinary));
        assert!(blocked.contains(crate::ui::label("database-busy")));
    }

    #[test]
    fn loading_a_detail_panel_does_not_recreate_a_missing_library() -> TestResult {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("missing.sqlite3");
        let result = run(&db, Some(ReferenceId(1)), Action::Load);
        assert!(!db.exists());
        assert!(result.is_err());
        Ok(())
    }

    #[test]
    fn file_changes_require_selection_but_snapshots_do_not() -> TestResult {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("data.db");
        let copy = dir.path().join("copy");
        let target = dir.path().join("restored");
        SqliteStore::open(&db)?;
        assert!(run(&db, None, Action::Refresh(missing_file())).is_err());
        SqliteStore::open(&db)?.full_backup(&copy, false, |_, _| {})?;
        SqliteStore::restore_snapshot(&copy, &target, &Default::default())?;
        assert!(target.join("library.sqlite3").is_file());
        Ok(())
    }

    #[test]
    fn row_menu_opens_the_main_or_unambiguous_pdf_only() {
        let main = Attachment {
            missing: false,
            ..missing_file()
        };
        let supplement = Attachment {
            id: 2,
            role: AttachmentRole::Supplement,
            ..main.clone()
        };
        assert_eq!(
            preferred_pdf(&[supplement.clone(), main.clone()]),
            Some(&main)
        );
        assert_eq!(
            preferred_pdf(std::slice::from_ref(&supplement)),
            Some(&supplement)
        );
        let another_main = Attachment {
            id: 3,
            ..main.clone()
        };
        assert_eq!(preferred_pdf(&[main, another_main]), None);
        assert_eq!(preferred_pdf(&[supplement.clone(), supplement]), None);
        assert_eq!(preferred_pdf(&[missing_file()]), None);
        assert_eq!(preferred_pdf(&[]), None);
    }

    fn missing_file() -> Attachment {
        Attachment {
            id: 1,
            work_id: ReferenceId(1),
            name: "main.pdf".into(),
            original_name: "main.pdf".into(),
            path: "main.pdf".into(),
            mode: AttachmentMode::Managed,
            role: AttachmentRole::Main,
            missing: true,
            sha256: None,
        }
    }

    pub(super) fn seed_work(db: &Path) -> TestResult<ReferenceId> {
        use reference_application::ReferenceStore;
        use reference_domain::CitationKey;

        let mut store = SqliteStore::open(db)?;
        let draft = scrinium_model::form::Draft {
            key: "sample".into(),
            title: "Sample".into(),
            ..Default::default()
        };
        let (key, work) = draft.parse().map_err(|_| "invalid work")?;
        let key = CitationKey::new(key).ok_or("invalid key")?;
        Ok(store.insert(&key, &work)?.ok_or("duplicate key")?)
    }

    pub(super) fn seed_missing(db: &Path, root: &Path) -> TestResult<Attachment> {
        let id = seed_work(db)?;
        let mut store = SqliteStore::open(db)?;
        Ok(store.import_attachment(id, root, "missing.pdf", AttachmentRole::Main)?)
    }

    #[test]
    fn quick_attachment_respects_the_library_mode_and_naming_rule() -> TestResult {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let id = seed_work(&db)?;
        let path = dir.path().join("article.pdf");
        std::fs::write(&path, b"%PDF-1.7 paper")?;
        let settings = crate::config::LibraryConfig {
            external_pdf: true,
            pdf_template: "{key}".into(),
            ..Default::default()
        };
        let files = run_configured(&db, Some(id), Action::AttachPdf(path.clone()), &settings)?
            .items
            .ok_or("missing list")?;
        assert_eq!(files[0].mode, AttachmentMode::External);
        assert_eq!(files[0].original_name, "article.pdf");
        assert_eq!(files[0].path.canonicalize()?, path.canonicalize()?);
        Ok(())
    }

    #[test]
    fn detail_pdf_actions_preserve_the_main_copy_and_open_the_selected_supplement() -> TestResult {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let id = seed_work(&db)?;
        let main = dir.path().join("paper.pdf");
        let extra = dir.path().join("appendix.PDF");
        std::fs::write(&main, b"%PDF-1.7 paper")?;
        std::fs::write(&extra, b"%PDF-1.7 appendix")?;
        let items = run(&db, Some(id), Action::AttachPdf(main.clone()))?
            .items
            .ok_or("missing attachment list")?;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].mode, AttachmentMode::Managed);
        assert_eq!(items[0].role, AttachmentRole::Main);
        assert_ne!(items[0].path, main);
        let updated = run(&db, Some(id), Action::AttachPdf(extra.clone()))?
            .items
            .ok_or("missing attachment list")?;
        assert_eq!(updated.len(), 2);
        assert_eq!(items[0], updated[0]);
        assert_eq!(updated[1].role, AttachmentRole::Supplement);
        assert_eq!(updated[1].mode, AttachmentMode::Managed);
        std::fs::remove_file(extra)?;
        assert_eq!(row_pdf(&db, id), Some((updated[0].path.clone(), false)));
        assert_eq!(row_pdf(&db, ReferenceId(id.0 + 1)), None);
        let open = run(&db, Some(id), Action::Open(updated[1].id, false))?;
        assert_eq!(open.open, Some((updated[1].path.clone(), false)));
        assert_eq!(open.items.as_ref(), Some(&updated));
        assert!(
            run(
                &db,
                Some(ReferenceId(id.0 + 1)),
                Action::Open(updated[1].id, false)
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn detail_pdf_action_reports_invalid_input_and_keeps_missing_main_associations() -> TestResult {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let missing = seed_missing(&db, dir.path())?;
        let selected = Some(missing.work_id);
        let file = dir.path().join("appendix.pdf");
        std::fs::write(&file, b"invalid")?;
        assert!(run(&db, selected, Action::AttachPdf(file.clone())).is_err());
        assert!(run(&db, selected, Action::Open(missing.id, false)).is_err());
        std::fs::write(&file, b"%PDF-1.7 appendix")?;
        let items = run(&db, selected, Action::AttachPdf(file))?
            .items
            .ok_or("missing attachment list")?;
        assert_eq!(items.len(), 2);
        assert_eq!(items[0], missing);
        assert_eq!(items[1].role, AttachmentRole::Supplement);
        Ok(())
    }

    #[test]
    fn review_is_library_wide_and_preserves_the_original_work_selection() -> TestResult {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let file = seed_missing(&db, dir.path())?;
        let result = run(&db, None, Action::Review)?;
        assert!(result.items.is_none() && result.open.is_none());
        let rows = result.review.ok_or("review not loaded")?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].citation_key.as_str(), "sample");
        assert_eq!(rows[0].file, file);
        assert!(
            !result
                .message
                .contains(dir.path().to_string_lossy().as_ref())
        );
        Ok(())
    }

    #[test]
    fn removal_requires_explicit_confirmation_and_the_original_work() -> TestResult {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let file = seed_missing(&db, dir.path())?;
        let id = file.work_id;
        for answer in [None, Some(0), Some(2)] {
            assert!(confirmed_removal(&file, answer).is_none());
        }
        let action = confirmed_removal(&file, Some(1)).ok_or("missing confirmation")?;
        assert!(run(&db, Some(ReferenceId(id.0 + 1)), action).is_err());
        let action = confirmed_removal(&file, Some(1)).ok_or("missing confirmation")?;
        let result = run(&db, Some(id), action)?;
        assert_eq!(result.items, Some(Vec::new()));
        assert_eq!(result.message, text("removed"));
        Ok(())
    }

    #[test]
    fn open_does_not_use_missing_or_non_pdf_targets() {
        let mut item = missing_file();
        assert!(!can_open(&item));
        item.missing = false;
        assert!(can_open(&item));
        item.path = "main.pdf.exe".into();
        assert!(!can_open(&item));
    }

    #[test]
    fn non_main_associations_do_not_prevent_adding_a_main_pdf() {
        let mut item = missing_file();
        for role in [AttachmentRole::Supplement, AttachmentRole::Other] {
            item.role = role;
            assert_eq!(
                default_role(std::slice::from_ref(&item)),
                AttachmentRole::Main
            );
        }
    }
}
