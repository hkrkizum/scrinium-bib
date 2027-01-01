/// Reject malformed records explicitly, preserving I/O and parsing errors.
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
