pub mod data;
pub mod storage;
use reference_citation::{Error, Warning};
use reference_domain::Reference;

pub type Result<T> = std::result::Result<T, &'static str>;

pub fn label(key: &'static str) -> &'static str {
    crate::i18n::journals(key).unwrap_or(key)
}

/// Apply the current device policy to temporary renderer inputs only.
pub fn apply(works: &mut [Reference]) -> reference_citation::Result<Vec<Warning>> {
    apply_at(&path(), works)
}

/// Return the same dictionary for previews and manuscript snapshots.
pub fn path() -> std::path::PathBuf {
    storage::path()
}

/// Resolve public metadata on a clone before binding manuscript sources.
pub fn apply_at(
    path: &std::path::Path,
    works: &mut [Reference],
) -> reference_citation::Result<Vec<Warning>> {
    let table = storage::load(path).map_err(|key| Error::Invalid(label(key).into()))?;
    Ok(table.apply(works))
}
