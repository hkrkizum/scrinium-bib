//! Background work and manuscript processing without UI dependencies.

pub mod backups;
pub mod batch;
pub mod child;
pub mod committed;
pub mod imports;
pub mod operations;
pub mod papers;
pub mod publishing;
pub mod renderer;
pub mod research;
pub mod samples;
pub mod semantic;
pub mod snapshot;
pub mod word_documents;
pub mod word_pages;
pub mod worker;

pub fn native_worker(backend: &str) {
    semantic::native::run(backend);
}
