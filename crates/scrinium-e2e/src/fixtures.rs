//! Public identifiers computed independently from persisted bytes.
pub mod pdf;
use crate::environment::Result;
use rusqlite::{Connection, OpenFlags};

/// Read only. Never create a missing product database.
pub fn read_db(path: &std::path::Path) -> Result<Connection> {
    Ok(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}
/// Encode the immutable 16-byte token, independently of the product.
pub fn citation_id(token: &[u8]) -> Result<String> {
    if token.len() != 16 {
        return Err(format!("expected 16 token bytes, observed {}", token.len()).into());
    }
    Ok(format!(
        "r{}",
        data_encoding::BASE32_NOPAD
            .encode(token)
            .to_ascii_lowercase()
    ))
}
/// Reject stale copies, including sentinel collisions.
pub fn verify_copy(before: &str, expected: &str, actual: &str) -> Result {
    if expected.is_empty() || expected == before || actual != expected {
        return Err(format!(
            "clipboard: expected {expected:?}, observed {actual:?}, previous {before:?}"
        )
        .into());
    }
    Ok(())
}
