//! Device-local journal names are consulted only on copies used for output.
mod data;
mod panel;
mod storage;
#[cfg(test)]
mod tests;

use super::contract::Manager;
use gpui::{Context, Window, prelude::*, px};
use gpui_kit::component::WindowExt as _;
use reference_citation::{Error, Warning};
use reference_domain::Reference;
use std::{collections::HashMap, sync::LazyLock};

type Result<T> = std::result::Result<T, &'static str>;

fn label(key: &'static str) -> &'static str {
    static TEXT: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
        include_str!("journals/ja.tsv")
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .collect()
    });
    TEXT.get(key).copied().unwrap_or(key)
}

/// Apply the current device policy to temporary renderer inputs only.
pub(super) fn apply(works: &mut [Reference]) -> reference_citation::Result<Vec<Warning>> {
    apply_at(&path(), works)
}

/// Return the same dictionary for previews and manuscript snapshots.
pub(crate) fn path() -> std::path::PathBuf {
    storage::path()
}

/// Resolve public metadata on a clone before binding manuscript sources.
pub(crate) fn apply_at(
    path: &std::path::Path,
    works: &mut [Reference],
) -> reference_citation::Result<Vec<Warning>> {
    let table = storage::load(path).map_err(|key| Error::Invalid(label(key).into()))?;
    Ok(table.apply(works))
}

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
