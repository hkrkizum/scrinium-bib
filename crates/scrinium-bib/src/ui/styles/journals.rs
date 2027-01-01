//! Device-local journal names are consulted only on copies used for output.

mod panel;

#[cfg(test)]
mod tests;

use super::contract::Manager;
use crate::services::operations::journals::{Result, data, label, storage};
pub(crate) use crate::services::operations::journals::{apply, apply_at, path};
use gpui::{Context, Window, prelude::*, px};
use gpui_kit::component::WindowExt as _;
impl Manager {
    /// Edit the device dictionary independently of the selected library's data.
    pub(super) fn open_journals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.plan.is_some() || window.has_active_dialog(cx) {
            return;
        }
        self.busy = true;
        cx.notify();
        let task = cx.background_spawn(async { storage::load(&storage::path()) });
        cx.spawn_in(window, async move |owner, cx| {
            let result = task.await;
            // A closed preview must not open a new dialog on another window.
            let _ = owner.update_in(cx, |this, window, cx| {
                this.busy = false;
                cx.notify();
                match result {
                    Ok(dictionary) => {
                        let owner = cx.weak_entity();
                        let seed = this.works.get(this.item).and_then(data::Entry::from_work);
                        let panel = cx.new(|cx| {
                            panel::Panel::new(owner, dictionary, seed, this.sample, window, cx)
                        });
                        window.open_dialog(cx, move |dialog, _, cx| {
                            let busy = panel.read(cx).busy;
                            dialog
                                .title(label("title"))
                                .centered()
                                .w(px(756.))
                                .overlay_closable(false)
                                .close_button(!busy)
                                .keyboard(!busy)
                                .child(panel.clone())
                        });
                    }
                    Err(key) => this.status = format!("{}  {}", label("title"), label(key)),
                }
            });
        })
        .detach();
    }
}
