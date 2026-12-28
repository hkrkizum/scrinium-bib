//! Resolve paths exclusively from trusted local attachments.
use crate::word_picker::Selection;
use reference_storage::SqliteStore;
use reference_word::protocol::{Mode, Request};
use std::path::{Path, PathBuf};

/// Validate the whole citation before resolving any of its main attachments.
pub(crate) fn resolve(path: &Path, library: &str, request: &Request) -> Option<Vec<PathBuf>> {
    if request.mode() != Mode::Pdf || SqliteStore::word_identity(path).ok()? != library {
        return None;
    }
    let selection = Selection::existing(path, library, request.cluster()?)?;
    let mut paths = Vec::new();
    for work in selection.works {
        if let Some((file, _)) = crate::files::row_pdf(path, work.id)
            && !paths.contains(&file)
        {
            paths.push(file);
        }
    }
    (!paths.is_empty()).then_some(paths)
}

/// Run after replying to Word so reading never occupies the COM request.
#[cfg(all(windows, target_arch = "x86_64", feature = "word"))]
pub(crate) fn show(paths: Vec<PathBuf>) {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            crate::dismiss::protect_composition(cx);
            crate::theme::install(&crate::config::app().unwrap_or_default(), cx);
            for path in paths {
                crate::viewer::open_pdf(path, cx);
            }
            cx.activate(true);
        });
}
