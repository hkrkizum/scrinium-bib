//! Keep automatic updates alive for the window and display actionable notices.
use crate::services::operations::updates::{AutoRefresh, Change, Report};
use crate::ui::{LibraryView, feedback::Toast, styles::label};
use gpui::{Context, Window};
use gpui_kit::component::WindowExt as _;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Default)]
struct Checked {
    reload: bool,
    attention: bool,
}

#[derive(Default)]
struct Notices {
    failed: bool,
    pending: bool,
    outputs: HashMap<PathBuf, Checked>,
}

impl Notices {
    fn include(&mut self, report: Report) {
        let Ok(rows) = report else {
            self.failed = true;
            return;
        };
        for row in rows {
            if row.result == Ok(Change::TrackingPending) {
                self.pending = true;
                continue;
            }
            let attention = row.needs_attention();
            let output = self.outputs.entry(row.target).or_default();
            output.attention = attention;
            // A later unchanged check must not hide an earlier catalog change.
            output.reload |= row.result == Ok(Change::Updated);
        }
    }

    fn check_projects(&mut self, mut check: impl FnMut(&Path, bool) -> bool) -> Checked {
        let mut projects = Checked::default();
        for (path, output) in &self.outputs {
            if check(path, output.attention) {
                projects.reload |= output.reload;
                projects.attention |= output.attention;
            } else {
                self.failed |= output.attention;
            }
        }
        projects
    }
}

impl LibraryView {
    pub(crate) fn start_exports(
        &mut self,
        initial: gpui::Task<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (reports, inbox) = async_channel::bounded::<Notices>(1);
        let queued = inbox.clone();
        let updates = AutoRefresh::start(&self.database, move |report| {
            crate::widgets::dismiss::trace("exports");
            if report.as_ref().is_ok_and(Vec::is_empty) {
                return;
            }
            // Only this thread sends. Merge whatever the window has not yet
            // received without ever making shutdown wait for the UI.
            let mut notices = queued.try_recv().unwrap_or_default();
            notices.include(report);
            let _ = reports.try_send(notices);
        });
        let Ok(updates) = updates else {
            initial.detach();
            window.push_notification(Toast::warning(label("sync-held")), cx);
            return;
        };
        self.style_session.refresh = Some(updates);
        self.style_session.updates = Some(cx.spawn_in(window, async move |view, cx| {
            // Start watching commits immediately. Only the UI needs the initial
            // catalog to distinguish project badges from ordinary link warnings.
            initial.await;
            while let Ok(report) = inbox.recv().await {
                if view
                    .update_in(cx, |this, window, cx| {
                        this.show_export_report(report, window, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn show_export_report(
        &mut self,
        mut report: Notices,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let projects =
            report.check_projects(|path, pending| self.writing.project_checked(path, pending));
        if projects.attention {
            self.results.notice = Some("project-pending");
        }
        if projects.reload {
            self.load_projects(cx);
        }
        if report.pending {
            window.push_notification(Toast::warning(label("sync-tracking-pending")), cx);
        }
        if report.failed {
            window.push_notification(Toast::warning(label("sync-held")), cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::operations::updates::{Problem, Receipt};

    #[test]
    fn startup_review_gets_a_badge_and_an_ordinary_update_does_not_reload_projects() {
        let mut notices = Notices::default();
        let project = PathBuf::from("project.json");
        notices.include(Ok(vec![
            Receipt {
                target: project.clone(),
                result: Ok(Change::NeedsReview),
            },
            Receipt {
                target: PathBuf::from("ordinary.json"),
                result: Ok(Change::Updated),
            },
        ]));
        let mut waiting = Vec::new();
        let projects = notices.check_projects(|path, attention| {
            if path != project.as_path() {
                return false;
            }
            if attention {
                waiting.push(path.to_owned());
            }
            true
        });
        assert_eq!(waiting, [project]);
        assert!(projects.attention);
        assert!(!projects.reload);
        assert!(!notices.failed);
    }

    #[test]
    fn delayed_notices_preserve_writes_and_the_latest_review_for_each_output() {
        let mut notices = Notices::default();
        let target = PathBuf::from("project.json");
        let row = |result| Receipt {
            target: target.clone(),
            result,
        };
        notices.include(Ok(vec![
            row(Ok(Change::Updated)),
            Receipt {
                target: PathBuf::from("other.json"),
                result: Err(Problem::ExternalEdit),
            },
        ]));
        notices.include(Ok(vec![row(Ok(Change::NeedsReview))]));
        assert!(notices.outputs[&target].attention);
        notices.include(Ok(vec![row(Ok(Change::Unchanged))]));
        assert!(!notices.outputs[&target].attention);
        assert!(notices.outputs[&target].reload);
        assert!(notices.outputs[&PathBuf::from("other.json")].attention);
        assert_eq!(notices.outputs.len(), 2);
    }
}
