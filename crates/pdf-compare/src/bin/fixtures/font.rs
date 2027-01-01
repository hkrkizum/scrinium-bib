//! Glyph lookup shared by the vector and raster fixture generators.
use pdf_compare::Result;
use ttf_parser::{Face, GlyphId};

/// Reject a missing glyph instead of emitting a replacement square into a probe.
pub(super) fn metrics(face: &Face, ch: char) -> Result<(GlyphId, f32)> {
    let glyph = face
        .glyph_index(ch)
        .ok_or_else(|| format!("missing glyph U+{:04X}", u32::from(ch)))?;
    let width = face.glyph_hor_advance(glyph).ok_or("missing glyph width")?;
    Ok((glyph, f32::from(width)))
}
