//! PDF selection and attachment jobs over caller-supplied capabilities.
use reference_domain::{
    ReferenceId,
    attachment::{Attachment, AttachmentRole, default_role, preferred_pdf},
};
use std::path::PathBuf;

/// Find the preferred available file, consulting viewer preferences only on a hit.
pub fn row_pdf<E>(
    id: ReferenceId,
    read: impl FnOnce(ReferenceId) -> Result<Vec<Attachment>, E>,
    external: impl FnOnce() -> bool,
) -> Result<Option<(PathBuf, bool)>, E> {
    let items = read(id)?;
    Ok(preferred_pdf(&items).map(|file| (file.path.clone(), external())))
}

/// Derive the next role from the latest snapshot and report only committed items.
pub fn attach_pdf<E>(
    mut items: Vec<Attachment>,
    write: impl FnOnce(AttachmentRole) -> Result<Attachment, E>,
) -> Result<Vec<Attachment>, E> {
    items.push(write(default_role(&items))?);
    Ok(items)
}

/// Partial success distinguishes an interruption from a rejected input.
#[derive(Default)]
pub struct Progress {
    /// Completed writes.
    pub saved: usize,
    /// The repository asked us to stop.
    pub busy: bool,
    /// The client cancelled the remaining writes.
    pub cancelled: bool,
}

/// Stop on contention or cancellation, skipping individual unreadable files.
pub fn add_many<I: IntoIterator, T, E>(
    files: I,
    mut cancelled: impl FnMut() -> bool,
    mut add: impl FnMut(I::Item) -> Result<T, E>,
    busy: impl Fn(&E) -> bool,
) -> Progress {
    let mut progress = Progress::default();
    for file in files {
        if cancelled() {
            progress.cancelled = true;
            break;
        }
        match add(file) {
            Ok(_) => progress.saved += 1,
            Err(error) if busy(&error) => {
                progress.busy = true;
                break;
            }
            Err(_) => {}
        }
    }
    progress
}
