//! Worker-only rendering. The input is the DOCX or ODT snapshot, never
//! a path, and no Word, browser, or external document converter is involved.

use super::{Atlas, LIMIT, map};
use std::io::{self, Write};
use wordcraft_doc::{Block, Document, SectionProps};
use wordcraft_fonts::FontDb;
use wordcraft_layout::{DocLayout, LayoutCache, layout};
use wordcraft_pdf::{PdfOptions, export_layout};
use wordcraft_render::{RenderOptions, render_page};

pub(super) const MAX_SIDE: u16 = 3072;

pub(super) fn edge(cap: u16) -> u16 {
    cap.clamp(8, MAX_SIDE)
}

fn scale(width: f32, height: f32, cap: u16) -> Option<f32> {
    // Reject invalid dimensions before WordCraft rounds a raster up to whole
    // pixels. Reserve one pixel for floating point rounding when fitting.
    if ![width, height]
        .iter()
        .all(|side| (1.0..=1_000_000.).contains(side))
    {
        return None;
    }
    Some(3.0_f32.min(f32::from(edge(cap) - 1) / width.max(height)))
}

pub(super) fn valid_size(width: u32, height: u32, cap: u16) -> bool {
    let sides = 1..=u32::from(edge(cap));
    sides.contains(&width) && sides.contains(&height)
}

// ODF header and footer bands are folded into the section margins.
// A successful PDF with its body outside the page would be misleading.
// Keep the native ODT available but reject unusable page geometry here.
fn has_text_room(section: &SectionProps) -> bool {
    let room = section.page_h - section.margin_top - section.margin_bottom;
    room.is_finite() && room >= 36.0
}

fn import_odt(bytes: &[u8]) -> io::Result<Document> {
    let shared = craft_odf::text::import(bytes).map_err(|_| io::ErrorKind::InvalidData)?;
    let doc = wordcraft_docx::from_shared_model(shared).map_err(|_| io::ErrorKind::InvalidData)?;
    if !has_text_room(&doc.last_section)
        || doc.body.iter().any(|block| {
            matches!(block.as_ref(), Block::Para(p) if p.section.as_ref().is_some_and(|s| !has_text_room(s)))
        })
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(doc)
}

/// A child holds exactly one snapshot. Layout and the system font catalog
/// survive page turns, never a manuscript save or project switch.
pub(super) struct Layout {
    doc: Document,
    layout: DocLayout,
    pdf: PdfOptions,
}

impl Layout {
    pub(super) fn new(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > LIMIT || !bytes.starts_with(b"PK\x03\x04") {
            return Err(io::ErrorKind::InvalidData.into());
        }
        // Scan concurrently with XML decoding. The first family lookup
        // joins the catalog scan, including local CJK fallbacks.
        FontDb::global().scan_in_background();
        // ODF packages start with an uncompressed mimetype entry. The
        // draft reader normalizes that entry before sending a proof.
        // Import through the shared model, without re-encoding as DOCX
        // or including the unrelated spreadsheet and HTML converters.
        let mut doc = if bytes.get(30..).is_some_and(|entry| {
            entry.starts_with(b"mimetypeapplication/vnd.oasis.opendocument.text")
        }) {
            import_odt(bytes)?
        } else {
            wordcraft_docx::read(bytes).map_err(|_| io::ErrorKind::InvalidData)?
        };
        map::prepare(&mut doc);
        let pdf = PdfOptions::default();
        let layout = layout(&doc, &mut LayoutCache::new(), &pdf.layout_options());
        if layout.pages.is_empty() || u32::try_from(layout.pages.len()).is_err() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self { doc, layout, pdf })
    }

    pub(super) fn atlas(&self) -> Atlas {
        Atlas::from_layout(&self.doc, &self.layout)
    }

    pub(super) fn write_pdf(&self, out: &mut impl Write) -> io::Result<()> {
        let bytes = export_layout(&self.doc, &self.layout, &self.pdf)
            .map_err(|_| io::ErrorKind::InvalidData)?;
        if bytes.len() > LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        out.write_all(&bytes)
    }

    /// Write the original four-field page header and the raster directly
    /// to the pipe, avoiding a second full-size image allocation.
    pub(super) fn write_page(
        &self,
        index: usize,
        compact: bool,
        cap: u16,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let count = self.layout.pages.len();
        let page = &self.layout.pages[index.min(count - 1)];
        let factor = scale(page.w, page.h, cap).ok_or(io::ErrorKind::InvalidData)?;
        let factor = if compact { factor.min(1.5) } else { factor };
        let options = RenderOptions {
            display: self.pdf.display_options(),
            baseline_snap: true,
            hinting: true,
            ..Default::default()
        };
        let image = render_page(&self.doc, page, factor, &options);
        if !valid_size(image.width, image.height, cap)
            || image.pixels.len() != (image.width * image.height * 4) as usize
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        for field in [count as u32, image.width, image.height, page.w.to_bits()] {
            out.write_all(&field.to_le_bytes())?;
        }
        out.write_all(&image.pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_input_is_not_a_preview_or_a_pdf() {
        let result = Layout::new(b"PK\x03\x04confidential");
        assert!(result.is_err_and(|error| !error.to_string().contains("confidential")));
    }

    #[test]
    fn scales_are_bounded_and_preserve_the_whole_page() {
        assert_eq!(scale(612., 792., MAX_SIDE), Some(3.));
        assert!(scale(4000., 600., u16::MAX).is_some_and(|s| s * 4000. <= 3072. && s > 0.));
        assert_eq!(scale(f32::INFINITY, 600., MAX_SIDE), None);
        assert_eq!(scale(600., f32::NAN, MAX_SIDE), None);
        assert_eq!(scale(0., 600., MAX_SIDE), None);
        assert_eq!(edge(0), 8);
        assert_eq!(edge(u16::MAX), 3072);
        assert!(!valid_size(256, 257, 256));
    }

    #[test]
    fn page_index_clamps_and_payload_matches_header() -> Result<(), Box<dyn std::error::Error>> {
        let package = wordcraft_docx::write(&Default::default())?;
        let document = Layout::new(&package)?;
        let mut output = Vec::new();
        document.write_page(usize::MAX, false, MAX_SIDE, &mut output)?;
        let (header, raster) = output.split_at_checked(16).ok_or("Missing page header")?;
        let [count, width, height, points] = header.as_chunks::<4>().0 else {
            return Err("Missing header".into());
        };
        assert_eq!(u32::from_le_bytes(*count), 1);
        assert!((500.0..700.0).contains(&f32::from_le_bytes(*points)));
        let width = u32::from_le_bytes(*width);
        let height = u32::from_le_bytes(*height);
        assert!((1..=3072).contains(&width) && (1..=3072).contains(&height));
        assert_eq!(raster.len(), (width * height * 4) as usize);
        let mut pdf = Vec::new();
        document.write_pdf(&mut pdf)?;
        assert!(pdf.starts_with(b"%PDF-"));
        Ok(())
    }
}
