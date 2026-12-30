//! Library startup, verified relocation and guarded switching.
mod chooser;
mod paths;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use gpui::{App, Context, WeakEntity, Window, prelude::*};
use gpui_kit::component::WindowExt as _;
use reference_storage::{SqliteStore, StorageError};

use self::paths::{automatic, create, existing, explicit, relocate};
use crate::ui::{LibraryView, config, label};

fn check_index(db: &Path) -> Result<bool, StorageError> {
    SqliteStore::open_existing(db)?.verify_search_index()
}

impl LibraryView {
    /// Run at most one repair at a time on the current live library.
    pub(super) fn can_verify_index(&self) -> bool {
        !self.unavailable
            && !self.verifying_index
            && !self.editor.saving
            && !self.classification.busy()
    }

    /// Refresh the active search after repairing its index.
    pub(super) fn verify_index(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_verify_index() {
            return;
        }
        struct Checking;
        self.verifying_index = true;
        window.push_notification(
            crate::ui::feedback::Toast::info(label("library-index-verifying"))
                .id::<Checking>()
                .autohide(false),
            cx,
        );
        let db = self.database.clone();
        let task = cx.background_spawn(async move { check_index(&db) });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            // A closed window no longer needs the result.
            let _ = view.update_in(cx, |this, window, cx| {
                this.verifying_index = false;
                let notice = match result {
                    Ok(true) => {
                        this.reload_in_place(cx);
                        crate::ui::feedback::Toast::success(label("library-index-repaired"))
                    }
                    Ok(false) => {
                        crate::ui::feedback::Toast::success(label("library-index-verified"))
                    }
                    Err(err) if err.is_busy() => {
                        crate::ui::feedback::Toast::warning(crate::ui::label("database-busy"))
                    }
                    Err(_) => {
                        crate::ui::feedback::Toast::error(label("library-index-verify-failed"))
                    }
                };
                window.push_notification(notice.id::<Checking>(), cx);
                cx.notify();
            });
        })
        .detach();
    }
}

fn legacy() -> PathBuf {
    PathBuf::from("local").join("scrinium.sqlite3")
}

fn switch_allowed(other_windows: usize, clean: bool) -> bool {
    other_windows == 1 && clean
}

/// Select the startup library, preserving explicit CLI create-on-first-use.
pub(crate) fn startup(requested: Option<PathBuf>, cx: &mut App) {
    if let Some(path) = requested {
        return launch(path, true, cx);
    }
    let Ok(settings) = config::app() else {
        return chooser::show(None, None, Some("library-config-error"), cx);
    };
    match automatic(settings.open_last_library, &config::recent(), &legacy()) {
        Some(path) => startup_existing(path, cx),
        None => chooser::show(None, None, None, cx),
    }
}

/// A restarted library process never creates a missing database.
pub(crate) fn startup_existing(path: PathBuf, cx: &mut App) {
    launch(path, false, cx);
}

fn launch(path: PathBuf, allow_create: bool, cx: &mut App) {
    let requested = path.clone();
    let task = cx.background_executor().spawn(async move {
        if allow_create {
            explicit(&requested)
        } else {
            existing(&requested)
        }
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| match result {
            Ok(db) => crate::ui::open_library(db, cx),
            Err(error) => chooser::show(None, Some(path), Some(error), cx),
        });
    })
    .detach();
}

/// Launch the library manager without releasing the current editor or worker.
pub(crate) fn manage(view: WeakEntity<LibraryView>, cx: &mut App) {
    chooser::show(Some(view), None, None, cx);
}
