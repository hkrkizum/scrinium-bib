//! Named, dynamic library views. Never persist matched IDs or display generations.

mod dialog;
#[cfg(test)]
mod tests;

use std::{io, path::Path};

use reference_application::PdfFilter;
#[cfg(test)]
use reference_application::SearchSort;
use reference_domain::Label;

use crate::{
    config::{self, Area, Filters, SavedView},
    contracts::{Query, Scope},
    ui::layout::Layout,
};

#[cfg(test)]
pub(crate) use crate::config::{Origin, test_view};
#[cfg(test)]
use crate::contracts::SearchField;

/// Transfer only supported table settings between a saved view and a window.
pub(super) trait ViewLayout: Sized {
    fn capture(query: &Query, labels: &[Label], layout: &Layout) -> Result<Self, &'static str>;
    fn restore_layout(
        &self,
        db: &Path,
        current: &Layout,
        name: &str,
    ) -> Result<Layout, &'static str>;
}

impl ViewLayout for SavedView {
    /// Save the last submitted query, not an unsubmitted draft in the search box.
    fn capture(query: &Query, labels: &[Label], layout: &Layout) -> Result<Self, &'static str> {
        let scope = labels
            .iter()
            .find(|label| query.scope == Scope::Label(label.id));
        Ok(Self {
            filters: Filters::capture(query, scope)?,
            columns: layout.saved().columns,
        })
    }

    fn restore_layout(
        &self,
        db: &Path,
        current: &Layout,
        name: &str,
    ) -> Result<Layout, &'static str> {
        let mut layout = None;
        let mut error = "preset-write-error";
        config::update_library(db, |cfg| {
            if cfg.views.get(name) != Some(self) {
                error = "preset-stale";
                return Err(io::Error::other(error));
            }
            // Views own the table columns. Keep the latest pane widths and
            // sidebar ordering even if another window changed them.
            let list = cfg.list.get_or_insert_with(|| current.saved());
            list.columns.clone_from(&self.columns);
            layout = Layout::restore(db, list);
            if layout.is_none() {
                error = "view-invalid";
                return Err(io::Error::other(error));
            }
            Ok(())
        })
        .map_err(|_| error)?;
        layout.ok_or("view-invalid")
    }
}
