//! Background work and manuscript processing without UI dependencies.

pub(crate) mod backups;
pub(crate) mod batch;
pub(crate) mod committed;
pub(crate) mod imports;
pub(crate) mod operations;
pub(crate) mod papers;
pub(crate) mod publishing;
pub(crate) mod renderer;
pub(crate) mod research;
pub(crate) mod samples;
pub(crate) mod semantic;
pub(crate) mod snapshot;
pub(crate) mod word_documents;
pub(crate) mod word_pages;
pub(crate) mod worker;

pub(crate) fn native_worker(backend: &str) {
    semantic::native::run(backend);
}
