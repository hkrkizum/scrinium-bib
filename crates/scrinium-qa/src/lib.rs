//! Offline verification for QA records. No product dependencies.
pub mod architecture;
pub mod baseline;
pub mod metrics;
pub mod performance;
pub mod plan;
mod process;
mod scenarios;
mod workloads;

mod error;
pub use crate::error::Result;
