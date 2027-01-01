//! Named, dynamic library views. Never persist matched IDs or display generations.

mod dialog;
#[cfg(test)]
mod tests;

use crate::{
    config::{Area, SavedView},
    contracts::Query,
    services::operations::presets,
    ui::layout::Layout,
};
use reference_application::PdfFilter;
use reference_domain::Label;

#[cfg(test)]
pub(crate) use crate::config::{Filters, Origin, test_view};
#[cfg(test)]
use crate::contracts::{Scope, SearchField};
#[cfg(test)]
use reference_application::SearchSort;

/// Adapt the current window's table settings to a portable view.
pub(super) trait ViewLayout: Sized {
    fn capture(query: &Query, labels: &[Label], layout: &Layout) -> Result<Self, &'static str>;
}

impl ViewLayout for SavedView {
    fn capture(query: &Query, labels: &[Label], layout: &Layout) -> Result<Self, &'static str> {
        presets::capture(query, labels, layout.saved())
    }
}
