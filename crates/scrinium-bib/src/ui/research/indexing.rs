//! Adapt renderer failure codes and progress messages for the search panel.
use super::*;
use crate::services::semantic::Failure;

pub(super) fn explain(error: Failure) -> String {
    describe(&error)
}

pub(super) fn describe(error: &Failure) -> String {
    match error {
        Failure::Stopped => t("stopped").into(),
        Failure::Worker => t("index-retry-error").into(),
        Failure::Stale => t("stale").into(),
        Failure::Database => t("db-error").into(),
        Failure::Trash => t("no-trash").into(),
        Failure::NoModel => t("model-off").into(),
        Failure::Empty => t("enter-text").into(),
        Failure::Protected => t("model-protect").into(),
        Failure::Model(detail) => detail.clone(),
    }
}

pub(super) fn notify(tx: &async_channel::Sender<String>, done: usize, total: usize, name: &str) {
    // The renderer can skip progress updates between frames.
    let _ = tx.try_send(format!("{}  {done} / {total}   {name}", t("indexing")));
}

pub(super) fn progress(done: usize, total: Option<usize>) -> String {
    let label = t("vector-progress");
    match total {
        Some(n) => format!("{label}  {done} / {n}"),
        None => format!("{label}  {done}"),
    }
}
