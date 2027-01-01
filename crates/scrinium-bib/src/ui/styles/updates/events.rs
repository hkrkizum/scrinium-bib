//! Batch committed changes. An idle library wakes only when a producer sends.
use crate::ui::{LibraryView, styles::label};
use crate::{config, services::operations::refresh};
use gpui::{AppContext as _, Context, Window};
use gpui_kit::component::WindowExt as _;
use std::time::Duration;

impl LibraryView {
    pub(crate) fn start_exports(&mut self, window: &Window, cx: &mut Context<Self>) {
        let path = self.database.clone();
        let inbox = config::changes::subscribe(&path);
        config::changes::changed(&path);
        self.style_session.updates = Some(cx.spawn_in(window, async move |view, cx| {
            while inbox.events.recv().await.is_ok() {
                cx.background_executor()
                    .timer(Duration::from_millis(650))
                    .await;
                // Any changes arriving during a write remain in the queue.
                let batch = inbox.take();
                crate::widgets::dismiss::trace("exports");
                let db = path.clone();
                let result = cx
                    .background_spawn(async move { refresh(&db, &batch) })
                    .await;
                if let Err(key) = result
                    && view
                        .update_in(cx, |_, window, cx| {
                            window.push_notification(
                                crate::ui::feedback::Toast::warning(label(key)),
                                cx,
                            )
                        })
                        .is_err()
                {
                    break;
                }
            }
        }));
    }
}
