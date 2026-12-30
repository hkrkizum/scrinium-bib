//! Batch committed changes. An idle library wakes only when a producer sends.
use crate::ui::{LibraryView, styles::label};
use crate::{
    config,
    services::publishing::{Outcome, Registry, Status},
};
use gpui::{AppContext as _, Context, Window};
use gpui_kit::component::WindowExt as _;
use std::{path::Path, time::Duration};

fn refresh(path: &Path) -> Outcome<()> {
    let registry = Registry::local(path)?;
    let mut held = false;
    for link in registry.list()? {
        if !matches!(
            registry.run(&link, None),
            Ok(Status::Same | Status::Updated)
        ) {
            held = true;
        }
    }
    if held { Err("sync-held") } else { Ok(()) }
}

impl LibraryView {
    pub(crate) fn start_exports(&mut self, window: &Window, cx: &mut Context<Self>) {
        let path = self.database.clone();
        let inbox = config::changes::subscribe(&path);
        config::changes::changed(&path);
        self.style_session.updates = Some(cx.spawn_in(window, async move |view, cx| {
            while inbox.recv().await.is_ok() {
                cx.background_executor()
                    .timer(Duration::from_millis(650))
                    .await;
                // Any changes arriving during a write remain in the queue.
                while inbox.try_recv().is_ok() {}
                let db = path.clone();
                let result = cx.background_spawn(async move { refresh(&db) }).await;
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
