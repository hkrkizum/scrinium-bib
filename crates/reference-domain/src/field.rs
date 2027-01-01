//! Lossless conversion between stored metadata and a single-line field.
/// Single-line inputs would otherwise silently drop these characters.
pub fn single_line(text: &str) -> String {
    text.replace(['\r', '\n', '\t'], " ")
}

/// Preserve the stored spelling when the user changed another field.
pub fn field_value(original: &str, display: &str) -> String {
    if original.contains(['\r', '\n', '\t']) && single_line(original) == display {
        original.to_owned()
    } else {
        display.to_owned()
    }
}
