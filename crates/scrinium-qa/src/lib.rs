//! Offline verification for QA records. No product dependencies.
pub mod architecture;
pub mod baseline;
pub mod images;
pub mod line_coverage;
pub mod metrics;
pub mod performance;
pub mod plan;
mod process;
pub mod product;
mod scenarios;
mod workloads;

mod error;
pub use crate::error::Result;
