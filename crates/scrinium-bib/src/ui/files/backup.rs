//! A two-step wizard: verify the exact paths and options, then explicitly
//! accept that preview. Closing or editing a field discards the preview.

use crate::services::operations::files::plan;
#[cfg(test)]
mod tests;

use crate::services::backups::Failure;
use crate::services::operations::files::RestoreOptions;
use crate::ui::theme::rgb;
use gpui::{
    App, Bounds, Context, Div, Entity, FontWeight, PathPromptOptions, Window, WindowBounds,
    WindowOptions, div, prelude::*, px, size, uniform_list,
};
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    spinner::Spinner,
    v_flex,
};
use std::path::{Path, PathBuf};

use self::plan::{Mode, Plan, Preview};
use super::text;
use crate::ui::{backups, config};

const SOURCE: usize = 0;
const RESCUE: usize = 1;
const TARGET: usize = 2;
const ORIGINAL: usize = 3;
const RECOVERED: usize = 4;
const LABELS: [&str; 5] = [
    "source",
    "rescue",
    "target",
    "original-db",
    "restore-target",
];
const ERROR: u32 = crate::ui::theme::ERROR;
const ACCENT: u32 = crate::ui::theme::ACCENT;

struct Wizard {
    db: PathBuf,
    restoring: bool,
    restore_guard: Option<backups::Operation>,
    paths: [Entity<InputState>; LABELS.len()],
    relink: bool,
    zip: bool,
    preview: Option<Preview>,
    busy: bool,
    status: Option<backups::Status>,
    loading: Option<gpui::Task<()>>,
    message: String,
    error: bool,
}

enum Job {
    Verify,
    Check(Plan),
    Save(Box<Preview>),
}
enum Reply {
    Verified(String, bool),
    Ready(Box<Preview>),
    Done(String),
}

fn absolute(value: &str) -> Option<PathBuf> {
    let path = PathBuf::from(value);
    (path.is_absolute() && !value.chars().any(char::is_control)).then_some(path)
}

fn original_path(current: &Path, value: &str) -> Option<PathBuf> {
    if value.is_empty() {
        std::path::absolute(current).ok()
    } else {
        absolute(value)
    }
}

/// Open the active library's backups independent of the reference selection.
pub(crate) fn open_backup(db: PathBuf, cx: &mut Context<crate::ui::LibraryView>) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(760.), px(680.)),
            cx,
        ))),
        window_min_size: Some(size(px(590.), px(475.))),
        ..crate::ui::window_options()
    };
    let opening =
        crate::ui::dock::open_form(options, text("backup-title"), cx, move |window, cx| {
            cx.new(|cx: &mut Context<Wizard>| {
                let closing = cx.entity();
                crate::ui::dock::guard(cx, move |_, cx| !closing.read(cx).busy);
                crate::ui::dismiss::on_escape(window, cx, |this, window, cx| {
                    if !this.blocked(cx) {
                        crate::ui::dock::close(window, cx);
                    }
                });
                let paths = LABELS.map(|label| {
                    let field = cx.new(|cx| InputState::new(window, cx).placeholder(text(label)));
                    cx.subscribe(&field, |this, _, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            this.changed(cx);
                        }
                    })
                    .detach();
                    field
                });
                let mut this = Wizard {
                    db,
                    restoring: false,
                    restore_guard: None,
                    paths,
                    relink: false,
                    zip: config::app().is_ok_and(|a| a.backup.zip),
                    preview: None,
                    busy: false,
                    status: None,
                    loading: None,
                    message: String::new(),
                    error: false,
                };
                cx.observe_global::<backups::IdleStatus>(|this, cx| {
                    if cx.try_global::<backups::IdleStatus>() == Some(&backups::IdleStatus::Waiting)
                    {
                        this.refresh(cx);
                    }
                    cx.notify();
                })
                .detach();
                this.refresh(cx);
                this
            })
        });
    crate::ui::feedback::observe_window(
        cx.weak_entity(),
        crate::policy::keymap::Action::Backup,
        opening,
        cx,
    );
}

impl Wizard {
    fn blocked(&self, cx: &App) -> bool {
        self.busy || self.paths.iter().any(|field| field.read(cx).is_composing())
    }

    // A restore destination must never inherit the active backup destination.
    fn destination(&self) -> usize {
        if self.restoring { RECOVERED } else { TARGET }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.preview = None;
        self.error = false;
        self.message.clear();
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let db = self.db.clone();
        let task = cx.background_spawn(async move { backups::status(&db) });
        // Supersede the initial read if a backup finishes while it is pending.
        self.loading = Some(cx.spawn(async move |view, cx| {
            let status = task.await.ok();
            // Status is advisory. A closed wizard does not need an update.
            let _ = view.update(cx, |this, cx| {
                this.status = status;
                this.loading = None;
                cx.notify();
            });
        }));
    }

    fn pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let pending = cx.prompt_for_paths(PathPromptOptions {
            files: index == ORIGINAL,
            directories: index != ORIGINAL,
            multiple: false,
            prompt: Some(text(LABELS[index]).into()),
        });
        self.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let answer = pending.await;
            // Closing the dialog cancels the pending choice.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match &answer {
                    Ok(Ok(None)) => {}
                    Ok(Ok(Some(paths)))
                        if let Some(value) = paths.first().and_then(|p| p.to_str()) =>
                    {
                        this.paths[index].update(cx, |field, cx| {
                            field.set_value(value.to_owned(), window, cx)
                        });
                        this.changed(cx);
                    }
                    _ => {
                        this.error = true;
                        this.message = text("directory-failed").into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn request(&self, cx: &App) -> Option<Plan> {
        let path = |index: usize| {
            let field = self.paths[index].read(cx);
            if field.is_composing() {
                return None;
            }
            let value = field.value();
            if index == ORIGINAL {
                original_path(&self.db, &value)
            } else {
                absolute(&value)
            }
        };
        let mode = if self.restoring {
            let rescue = if self.paths[RESCUE].read(cx).value().is_empty() {
                None
            } else {
                Some(path(RESCUE)?)
            };
            Mode::Restore {
                source: path(SOURCE)?,
                options: RestoreOptions {
                    library: Some(path(ORIGINAL)?),
                    rescue,
                    relink: self.relink,
                    allow_partial: false,
                },
            }
        } else {
            Mode::Backup { zip: self.zip }
        };
        Some(Plan {
            target: path(self.destination())?,
            mode,
        })
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(plan) = self.request(cx) else {
            self.error = true;
            self.message = text("absolute").into();
            cx.notify();
            return;
        };
        let job = if let Some(preview) = self.preview.take().filter(|p| p.plan == plan) {
            self.message = text(if self.restoring {
                "restoring"
            } else {
                "saving"
            })
            .into();
            Job::Save(Box::new(preview))
        } else {
            self.message = text("preflight-busy").into();
            Job::Check(plan)
        };
        self.run(job, cx);
    }

    fn run(&mut self, job: Job, cx: &mut Context<Self>) {
        let checking = matches!(job, Job::Check(_));
        let verifying = matches!(job, Job::Verify);
        self.busy = true;
        self.error = false;
        cx.notify();
        let db = self.db.clone();
        let (progress, updates) = async_channel::bounded(1);
        let task = cx.background_spawn(async move {
            match job {
                Job::Verify => {
                    backups::verify(&db).map(|(message, valid)| Reply::Verified(message, valid))
                }
                Job::Check(plan) => plan
                    .check(&db)
                    .map(|p| Reply::Ready(Box::new(p)))
                    .map_err(Failure::from),
                Job::Save(preview) => {
                    let partial = preview.review.stats().missing > 0;
                    let result = preview
                        .execute(&db, partial, move |done, total| {
                            // A pending progress frame is sufficient. Never stall
                            // a write while the UI catches up with a large batch.
                            let _ = progress.try_send((done, total));
                        })
                        .map(|outcome| Reply::Done(outcome.message));
                    if result.as_ref().is_err_and(|e| !e.is_busy())
                        && let Some(updated) = preview.recheck(&db)
                    {
                        return Ok(Reply::Ready(Box::new(updated)));
                    }
                    result.map_err(Failure::from)
                }
            }
        });
        cx.spawn(async move |view, cx| {
            while let Ok((done, total)) = updates.recv().await {
                if view
                    .update(cx, |this, cx| {
                        this.message = format!("{}   PDF  {done} / {total}", text("saving"));
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let answer = task.await;
            // The operating system may have closed the window during I/O.
            let _ = view.update(cx, |this, cx| {
                this.busy = false;
                this.message.clear();
                match answer {
                    Ok(Reply::Verified(message, valid)) => {
                        this.error = !valid;
                        this.message = message;
                        this.refresh(cx);
                    }
                    Ok(Reply::Ready(preview)) => {
                        if !preview.changes.is_empty() {
                            this.error = true;
                            this.message = backups::word("review-stale").into();
                        }
                        this.preview = Some(*preview);
                    }
                    Ok(Reply::Done(message)) => {
                        this.message = message;
                        this.refresh(cx);
                    }
                    Err(err) => {
                        this.error = true;
                        this.message = if err == Failure::Busy {
                            crate::ui::label("database-busy")
                        } else if err == Failure::Nested {
                            backups::word("nested")
                        } else if verifying {
                            text("status-unavailable")
                        } else if checking {
                            text("preflight-failed")
                        } else {
                            text("write-failed")
                        }
                        .into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn location(key: &'static str, path: Option<&Path>, fallback: &'static str) -> Div {
        let value = path.and_then(Path::to_str).map(str::to_owned);
        h_flex()
            .gap_2()
            .w_full()
            .h(px(28.))
            .child(div().w(px(155.)).child(text(key)))
            .child(
                div().flex_1().min_w_0().truncate().child(
                    path.map(|p| p.display().to_string())
                        .unwrap_or_else(|| fallback.into()),
                ),
            )
            .child(
                Button::new(key)
                    .ghost()
                    .small()
                    .label(text("copy-path"))
                    .disabled(value.is_none())
                    .when_some(value, |button, value| {
                        button.tooltip(value.clone()).on_click(move |_, _, cx| {
                            crate::ui::style_clipboard::plain(value.clone(), cx);
                        })
                    }),
            )
    }

    fn generations(&self, status: &backups::Status, cx: &Context<Self>) -> Div {
        v_flex()
            .gap_1()
            .flex_shrink_0()
            .child(backups::word("generation-list"))
            .children(
                status
                    .generations
                    .iter()
                    .enumerate()
                    .map(|(i, (path, info))| {
                        let path = path.clone();
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(format!("{}   {info}", i + 1)),
                            )
                            .child(
                                Button::new(("restore-generation", i as u64))
                                    .small()
                                    .outline()
                                    .tooltip(path.clone())
                                    .disabled(self.busy)
                                    .label(backups::word("generation-select"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if !this.blocked(cx) && this.restoring {
                                            this.paths[SOURCE].update(cx, |field, cx| {
                                                field.set_value(path.clone(), window, cx)
                                            });
                                            this.changed(cx);
                                        }
                                    })),
                            )
                    }),
            )
    }

    fn folder(&self, index: usize, cx: &Context<Self>) -> Div {
        h_flex()
            .gap_2()
            .w_full()
            .child(div().w(px(155.)).child(text(LABELS[index])))
            .child(
                div().min_w_0().flex_1().child(
                    Input::new(&self.paths[index])
                        .aria_label(text(LABELS[index]))
                        .disabled(self.busy),
                ),
            )
            .child(
                Button::new(LABELS[index])
                    .outline()
                    .small()
                    .disabled(self.busy)
                    .label(text("choose-dir"))
                    .on_click(cx.listener(move |this, _, window, cx| this.pick(index, window, cx))),
            )
    }

    fn summary(&self, preview: &Preview, cx: &Context<Self>) -> Div {
        let stats = preview.review.stats();
        let title = if stats.automatic {
            "auto-source"
        } else if self.restoring && stats.library_id.is_empty() {
            "legacy-source"
        } else if self.restoring {
            "restore-summary"
        } else {
            "save-summary"
        };
        let available = preview.free >= preview.needed;
        let counts = format!(
            "{} {}  ({} {})     {} {}     {} {}     {} {}",
            text("work"),
            stats.works,
            text("trash"),
            stats.trashed,
            text("managed"),
            stats.managed,
            text("external"),
            stats.external,
            text("missing"),
            stats.missing
        );
        let capacity = format!(
            "{} {}   /   {} {}",
            text("needed"),
            backups::size(preview.needed),
            text("free"),
            backups::size(preview.free)
        );
        v_flex()
            .w_full()
            .flex_none()
            .gap_1()
            .rounded_md()
            .p_3()
            .bg(rgb(0xffffff))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(text(title)))
            .when(!preview.changes.is_empty(), |panel| {
                panel.child(div().text_color(rgb(ERROR)).child(preview.changes.clone()))
            })
            .child(counts)
            .child(
                div()
                    .text_color(rgb(if available { ACCENT } else { ERROR }))
                    .child(capacity),
            )
            .when(!available, |panel| {
                panel.child(div().text_color(rgb(ERROR)).child(text("space-short")))
            })
            .when(stats.missing > 0, |panel| {
                panel
                    .child(div().text_color(rgb(ERROR)).child(text(if self.restoring {
                        "partial-restore-warning"
                    } else {
                        "partial-save-warning"
                    })))
                    .child(
                        div()
                            .text_size(px(12.))
                            .child(backups::word("missing-rows")),
                    )
                    .child(
                        uniform_list(
                            "backup-missing",
                            preview.review.missing().len(),
                            cx.processor(|this, range: std::ops::Range<usize>, _, _| {
                                range
                                    .filter_map(|index| {
                                        let pdf =
                                            this.preview.as_ref()?.review.missing().get(index)?;
                                        Some(
                                            div()
                                                .h(px(24.))
                                                .text_size(px(13.))
                                                .truncate()
                                                .child(plan::describe(pdf)),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .w_full()
                        .h(px(24. * stats.missing.min(5) as f32)),
                    )
            })
    }
}

impl Render for Wizard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let restoring = self.restoring;
        let confirm = match &self.preview {
            None => "preflight",
            Some(p) if p.review.stats().missing > 0 && restoring => "restore-partial",
            Some(p) if p.review.stats().missing > 0 => "save-partial",
            _ if restoring => "restore-confirm",
            _ => "save-confirm",
        };
        let active = if restoring { self.relink } else { self.zip };
        let option = if restoring {
            "restore-links"
        } else {
            "zip-option"
        };
        let status = self.status.as_ref();
        let unavailable = if self.loading.is_some() {
            text("status-loading")
        } else {
            text("status-unavailable")
        };
        v_flex()
            .size_full()
            .p_5()
            .gap_3()
            .bg(rgb(0xf5f8fa))
            .text_size(px(14.))
            .text_color(rgb(0x1c303f))
            .child(
                h_flex()
                    .gap_2()
                    .h(px(30.))
                    .flex_shrink_0()
                    .children(
                        [("full-title", false), ("restore", true)].map(|(key, target)| {
                            super::choice(key, restoring == target, self.busy).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    if !this.blocked(cx) && this.restoring != target {
                                        this.restoring = target;
                                        // An automatic rotation must not remove the source
                                        // while the user reviews a restore generation.
                                        this.restore_guard =
                                            target.then(backups::Operation::restore);
                                        this.changed(cx);
                                    }
                                }),
                            )
                        }),
                    )
                    .when_some(
                        cx.try_global::<backups::IdleStatus>()
                            .copied()
                            .and_then(backups::IdleStatus::message),
                        |bar, message| {
                            bar.child(div().flex_1().min_w_0().text_size(px(12.)).child(message))
                        },
                    ),
            )
            .child(
                v_flex()
                    .id("backup-options")
                    .min_h_0()
                    .flex_1()
                    .gap_3()
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .flex_shrink_0()
                            .text_size(px(13.))
                            .child(Self::location("current-db", Some(&self.db), ""))
                            .child(Self::location(
                                "auto-location",
                                status.and_then(|s| s.automatic_root.as_deref()),
                                if status.is_some() {
                                    text("unconfigured")
                                } else {
                                    ""
                                },
                            ))
                            .child(Self::location(
                                "full-location",
                                status.and_then(|s| s.full_path.as_deref()),
                                if status.is_some() { text("never") } else { "" },
                            )),
                    )
                    // Reserve the usual two lines while reading the history so
                    // the path under the pointer does not change as it arrives.
                    .child(div().min_h(px(45.)).text_color(rgb(0x465b68)).child(
                        status.map_or_else(|| unavailable.to_owned(), |s| s.message.clone()),
                    ))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("verify-latest-backup")
                                    .outline()
                                    .small()
                                    .label(backups::word("verify"))
                                    .disabled(self.busy)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if !this.busy {
                                            this.changed(cx);
                                            this.message = backups::word("verify-running").into();
                                            this.run(Job::Verify, cx);
                                        }
                                    })),
                            )
                            .child(div().text_size(px(13.)).child(backups::word("verify-hint"))),
                    )
                    .child(text(if restoring {
                        "restore-hint"
                    } else {
                        "save-hint"
                    }))
                    .when(restoring, |panel| {
                        panel
                            .child(self.folder(SOURCE, cx))
                            .child(self.folder(RESCUE, cx))
                    })
                    .child(self.folder(self.destination(), cx))
                    .when(restoring, |panel| panel.child(self.folder(ORIGINAL, cx)))
                    .child(
                        h_flex().gap_2().child(
                            super::choice(option, active, self.busy)
                                .label(format!(
                                    "{}   {}",
                                    text(option),
                                    if active { "ON" } else { "OFF" }
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if restoring {
                                        this.relink = !this.relink;
                                    } else {
                                        this.zip = !this.zip;
                                    }
                                    this.changed(cx);
                                })),
                        ),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(0x465b68))
                            .child(text(if restoring { "link-hint" } else { "zip-hint" })),
                    )
                    .when_some(
                        status.filter(|s| {
                            restoring && self.preview.is_none() && !s.generations.is_empty()
                        }),
                        |panel, s| panel.child(self.generations(s, cx)),
                    )
                    .when_some(self.preview.as_ref(), |panel, p| {
                        panel.child(self.summary(p, cx))
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .min_h(px(42.))
                    .when(self.busy, |row| row.child(Spinner::new().small()))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_color(rgb(if self.error { ERROR } else { ACCENT }))
                            .child(self.message.clone()),
                    )
                    .child(
                        Button::new("backup-submit")
                            .primary()
                            .disabled(
                                self.busy
                                    || self.preview.as_ref().is_some_and(|p| p.needed > p.free),
                            )
                            .label(text(confirm))
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    )
                    .child(
                        Button::new("backup-cancel")
                            .outline()
                            .disabled(self.busy)
                            .label(text("cancel"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if !this.blocked(cx) {
                                    crate::ui::dock::close(window, cx);
                                }
                            })),
                    ),
            )
    }
}
