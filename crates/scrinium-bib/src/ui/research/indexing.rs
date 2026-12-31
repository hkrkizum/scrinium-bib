//! Adapt renderer failure codes and progress messages for the search panel.
use super::*;
use crate::services::semantic::{self, Failure, pdf};
use crate::ui::viewer;
use std::{path::Path, sync::atomic::AtomicBool};

pub(super) fn explain(error: Failure) -> String {
    match error {
        Failure::Stopped => t("stopped").into(),
        Failure::Stale => t("stale").into(),
        Failure::Database => t("db-error").into(),
        Failure::Trash => t("no-trash").into(),
        Failure::NoModel => t("model-off").into(),
        Failure::Empty => t("enter-text").into(),
        Failure::Protected => t("model-protect").into(),
        Failure::Model(detail) => detail,
    }
}

pub(super) fn refresh(
    path: &Path,
    ids: &[ReferenceId],
    force: bool,
    stop: &AtomicBool,
    tx: &async_channel::Sender<String>,
) -> Result<(), String> {
    semantic::pdf::refresh(
        path,
        ids,
        force,
        stop,
        |done, total, name| {
            // The renderer can skip progress updates between frames.
            let _ = tx.try_send(format!("{}  {done} / {total}   {name}", t("indexing")));
        },
        |bytes, stop| {
            viewer::extract_pages(bytes, stop).map_err(|error| match error {
                viewer::Failure::Locked => pdf::Decode::Locked,
                viewer::Failure::Stopped => pdf::Decode::Stopped,
                _ => pdf::Decode::Failed,
            })
        },
    )
    .map_err(explain)
}

pub(super) fn progress(done: usize, total: Option<usize>) -> String {
    let label = t("vector-progress");
    match total {
        Some(n) => format!("{label}  {done} / {n}"),
        None => format!("{label}  {done}"),
    }
}
