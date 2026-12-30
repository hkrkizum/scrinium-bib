//! Show the immutable audit that the user is about to confirm.

use super::{Action, Files, Picker, mode_name, open_files, text};
use crate::ui::theme::rgb;
use gpui::{
    Context, Div, ExternalPaths, FontWeight, PromptButton, PromptLevel, Window, div, prelude::*,
    px, uniform_list,
};
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    spinner::Spinner,
    v_flex,
};
use reference_storage::{
    AttachmentAudit, AttachmentHealth as Health, AttachmentMatch as Match, SqliteStore,
    StorageError,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

const STATES: [(Health, &str); 4] = [
    (Health::Unavailable, "audit-unavailable"),
    (Health::Changed, "audit-changed"),
    (Health::Unresolved, "audit-unresolved"),
    (Health::Verified, "audit-verified"),
];

pub(super) struct Report {
    audit: Arc<AttachmentAudit>,
    root: Option<PathBuf>,
    order: Vec<usize>,
    count: usize,
    summary: String,
}

impl Report {
    pub(super) fn check(db: &Path, root: Option<PathBuf>) -> Result<Self, StorageError> {
        let audit = SqliteStore::audit_attachments(db, root.as_deref())?;
        let stamp = time::OffsetDateTime::from_unix_timestamp(audit.checked_at())
            .map_err(|_| StorageError::Attachment)?;
        let mut summary = format!(
            "{} {} {:02}:{:02} UTC",
            text("audit-time"),
            stamp.date(),
            stamp.hour(),
            stamp.minute()
        );
        let mut order = Vec::with_capacity(audit.rows().len());
        for (status, label) in STATES {
            let before = order.len();
            order.extend(
                audit
                    .rows()
                    .iter()
                    .enumerate()
                    .filter_map(|(i, (_, state, _))| (*state == status).then_some(i)),
            );
            summary.push_str(&format!("    {} {}", text(label), order.len() - before));
        }
        // Confirmable rows first, then other problems, then verified files.
        order.sort_by_key(|i| !matches!(audit.rows()[*i].2, Match::Unique(_)));
        Ok(Self {
            count: audit.repairable(),
            audit: Arc::new(audit),
            root,
            order,
            summary,
        })
    }

    fn confirm(&self, answer: Option<usize>) -> Option<Action> {
        (self.count > 0 && answer == Some(1)).then(|| Action::Repair(self.audit.clone()))
    }

    fn row(&self, index: usize, busy: bool, cx: &Context<Files>) -> Option<Div> {
        let (row, health, proposal) = self.audit.rows().get(*self.order.get(index)?)?;
        let file = &row.file;
        let key = row.citation_key.as_str().to_owned();
        let work = file.work_id;
        let id = file.id as u64;
        let label = STATES.iter().find(|(state, _)| state == health)?.1;
        let old = file.path.display().to_string();
        let mut paths = old.clone();
        let evidence = match proposal {
            Match::Unique(path) => {
                paths.push_str(&format!("\n{}", path.display()));
                format!("{}  {}", text("audit-exact"), path.display())
            }
            Match::Absent => text("audit-none").to_owned(),
            Match::Ambiguous => text("audit-ambiguous").to_owned(),
            Match::NotSearched if row.in_trash => text("trash").to_owned(),
            Match::NotSearched => String::new(),
        };
        Some(
            h_flex()
                .h(px(78.))
                .w_full()
                .gap_2()
                .px_2()
                .border_b_1()
                .border_color(rgb(0xdce3e8))
                .child(
                    Button::new(("audit-work", id))
                        .small()
                        .outline()
                        .disabled(row.in_trash || busy)
                        .child(div().w(px(120.)).truncate().child(key))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            open_files(this.db.clone(), Some(work), cx)
                        })),
                )
                .child(
                    v_flex()
                        .min_w_0()
                        .flex_1()
                        .text_size(px(13.))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .child(format!(
                                    "{}    {}  /  {}",
                                    text(label),
                                    text(mode_name(file.mode)),
                                    file.name
                                )),
                        )
                        .child(div().truncate().text_color(rgb(0x566976)).child(old))
                        .child(
                            div()
                                .truncate()
                                .text_color(rgb(if matches!(proposal, Match::Unique(_)) {
                                    crate::ui::theme::ACCENT
                                } else {
                                    crate::ui::theme::ERROR
                                }))
                                .child(evidence),
                        ),
                )
                .child(
                    Button::new(("audit-copy", id))
                        .small()
                        .ghost()
                        .label(text("copy-path"))
                        .disabled(paths.is_empty())
                        .on_click(cx.listener(move |_, _, _, cx| {
                            crate::ui::style_clipboard::plain(paths.clone(), cx)
                        })),
                ),
        )
    }
}

impl Files {
    fn confirm_repair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(report) = &self.audit else { return };
        if self.busy || report.count == 0 {
            return;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!(
                "{}{} {}",
                report.count,
                text("unit"),
                text("audit-question")
            ),
            Some(text("audit-scope")),
            &[
                PromptButton::cancel(text("cancel")),
                PromptButton::new(text("audit-repair")),
            ],
            cx,
        );
        self.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let response = answer.await.ok();
            // Closing a prompt or its window leaves the library untouched.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                if let Some(action) = this.audit.as_ref().and_then(|r| r.confirm(response)) {
                    this.start(action, window, cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn audit_panel(&self, report: &Report, cx: &mut Context<Self>) -> Div {
        let list = uniform_list(
            "pdf-audit",
            report.order.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| this.audit.as_ref()?.row(i, this.busy, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .w_full()
        .flex_1()
        .min_h_0();
        let caption = report
            .root
            .as_ref()
            .map(|r| r.display().to_string())
            .unwrap_or_else(|| text("audit-drop").to_owned());
        v_flex()
            .size_full()
            .p_5()
            .gap_3()
            .bg(rgb(0xf5f8fa))
            .text_color(rgb(0x1c303f))
            .text_size(px(14.))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(20.))
                            .child(text("audit")),
                    )
                    .child(
                        Button::new("audit-recheck")
                            .outline()
                            .small()
                            .disabled(self.busy)
                            .label(text("reload"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                let root = this.audit.as_ref().and_then(|r| r.root.clone());
                                this.start(Action::Audit(root), window, cx);
                            })),
                    )
                    .child(
                        Button::new("audit-close")
                            .outline()
                            .small()
                            .disabled(self.busy)
                            .label(text("review-back"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.audit = None;
                                this.message.clear();
                                if this.selected.is_some() {
                                    this.start(Action::Load, window, cx);
                                } else {
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .child(div().text_size(px(13.)).child(report.summary.clone()))
            .child(
                h_flex()
                    .id("audit-source")
                    .gap_2()
                    .p_2()
                    .bg(rgb(crate::ui::theme::TINT))
                    .child(
                        Button::new("audit-find")
                            .small()
                            .outline()
                            .disabled(self.busy)
                            .label(text("audit-folder"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.pick(Picker::Folder, window, cx)
                            })),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(caption))
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                        if let [root] = paths.paths() {
                            this.start(Action::Audit(Some(root.clone())), window, cx);
                        }
                    })),
            )
            .child(div().text_size(px(13.)).child(text("audit-scope")))
            .child(list)
            .child(
                h_flex()
                    .gap_2()
                    .when(self.busy, |status| status.child(Spinner::new().small()))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(13.))
                            .child(self.message.clone()),
                    )
                    .child(
                        Button::new("audit-apply")
                            .primary()
                            .disabled(self.busy || report.count == 0)
                            .label(format!(
                                "{}{}  {}",
                                report.count,
                                text("unit"),
                                text("audit-repair")
                            ))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.confirm_repair(window, cx)),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        Action, run,
        tests::{TestResult, seed_work},
        text,
    };
    use reference_storage::{AttachmentMode, AttachmentRole, SqliteStore};
    use std::fs;

    #[test]
    fn audit_without_selection_only_repairs_after_accepting_this_preview() -> TestResult {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let work = seed_work(&db)?;
        let mut store = SqliteStore::open_existing(&db)?;
        let old = dir.path().join("old.pdf");
        let folder = dir.path().join("moved");
        fs::create_dir(&folder)?;
        let moved = folder.join("new.pdf");
        fs::write(&old, b"%PDF-1.7 body")?;
        store.attach(work, &old, AttachmentRole::Main, AttachmentMode::External)?;
        fs::rename(&old, &moved)?;
        let result = run(&db, None, Action::Audit(None))?
            .audit
            .ok_or("inspection")?;
        assert!(result.confirm(Some(1)).is_none());
        assert!(result.summary.contains(text("audit-unavailable")));
        let preview = run(&db, None, Action::Audit(Some(folder)))?
            .audit
            .ok_or("preview")?;
        assert!(preview.confirm(None).is_none());
        assert!(preview.confirm(Some(0)).is_none());
        assert_eq!(store.attachments(work)?[0].path, old);
        let action = preview.confirm(Some(1)).ok_or("confirmed")?;
        let result = run(&db, Some(work), action)?;
        assert!(result.message.contains(text("audit-done")));
        assert_eq!(result.items.ok_or("missing items")?[0].path, moved);
        assert!(run(&db, None, preview.confirm(Some(1)).ok_or("stale")?).is_err());
        Ok(())
    }
}
