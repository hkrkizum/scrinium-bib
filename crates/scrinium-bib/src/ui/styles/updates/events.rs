//! Keep automatic updates alive for the window and display actionable notices.
use crate::services::operations::updates::AutoRefresh;
use crate::ui::{LibraryView, feedback::Toast, styles::label};
use gpui::{Context, Window};
use gpui_kit::component::WindowExt as _;

impl LibraryView {
    pub(crate) fn start_exports(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (warnings, inbox) = async_channel::bounded(1);
        let updates = AutoRefresh::start(&self.database, move |report| {
            crate::widgets::dismiss::trace("exports");
            if !report.is_ok_and(|rows| rows.iter().all(|row| !row.needs_attention())) {
                // Repeated warnings have the same action. The window may already be closed.
                let _ = warnings.try_send(());
            }
        });
        let Ok(updates) = updates else {
            window.push_notification(Toast::warning(label("sync-held")), cx);
            return;
        };
        self.style_session.refresh = Some(updates);
        self.style_session.updates = Some(cx.spawn_in(window, async move |view, cx| {
            while inbox.recv().await.is_ok() {
                if view
                    .update_in(cx, |_, window, cx| {
                        window.push_notification(Toast::warning(label("sync-held")), cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
}
