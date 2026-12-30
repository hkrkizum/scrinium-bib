//! Worker protocol values independent of the PDF decoder.
/// Maximum Unicode scalars per page, including inferred separators.
pub const MAX_CHARS: usize = 100_000;

/// One Unicode scalar and its selection rectangle in top-left device coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Glyph(pub char, pub [u16; 4]);

/// Failures communicated to the desktop without exposing document contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Malformed PDF, page, or geometry.
    Damaged,
    /// A configured resource limit was exceeded.
    TooLarge,
    /// Password-protected or unsupported encryption.
    Locked,
}
