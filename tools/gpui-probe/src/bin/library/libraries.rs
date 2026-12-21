//! Library startup, verified relocation and guarded switching.
mod chooser;
mod paths;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use gpui::{App, WeakEntity};

use self::paths::{automatic, create, existing, explicit, relocate};
use crate::{LibraryView, config};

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
            Ok(db) => crate::open_library(db, cx),
            Err(error) => chooser::show(None, Some(path), Some(error), cx),
        });
    })
    .detach();
}

/// Launch the library manager without releasing the current editor or worker.
pub(crate) fn manage(view: WeakEntity<LibraryView>, cx: &mut App) {
    chooser::show(Some(view), None, None, cx);
}
