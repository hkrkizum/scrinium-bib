//! Keep automatic updates alive for the window and display actionable notices.
use crate::services::operations::updates::{AutoRefresh, Change};
use crate::ui::{LibraryView, feedback::Toast, styles::label};
use gpui::{Context, Window};
use gpui_kit::component::WindowExt as _;

impl LibraryView {
    pub(crate) fn start_exports(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (warnings, inbox) = async_channel::bounded(2);
        let updates = AutoRefresh::start(&self.database, move |report| {
            crate::widgets::dismiss::trace("exports");
            let mut pending = false;
            let mut held = report.is_err();
            if let Ok(rows) = report {
                for row in rows {
                    if row.result == Ok(Change::TrackingPending) {
                        pending = true;
                    } else {
                        held |= row.needs_attention();
                    }
                }
            }
            // One warning per action. The window may already be closed.
            if pending {
                let _ = warnings.try_send("sync-tracking-pending");
            }
            if held {
                let _ = warnings.try_send("sync-held");
            }
        });
        let Ok(updates) = updates else {
            window.push_notification(Toast::warning(label("sync-held")), cx);
            return;
        };
        self.style_session.refresh = Some(updates);
        self.style_session.updates = Some(cx.spawn_in(window, async move |view, cx| {
            while let Ok(key) = inbox.recv().await {
                if view
                    .update_in(cx, |_, window, cx| {
                        window.push_notification(Toast::warning(label(key)), cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
}
