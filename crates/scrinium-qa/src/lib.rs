//! Offline verification for QA records. No product dependencies.
pub mod baseline;
pub mod plan;

/// Reject malformed records explicitly, preserving I/O and parsing errors.
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
