//! Worker-only rendering. The input is the formatted DOCX snapshot, never
//! a path, and no Word, browser, or external document converter is involved.

use wordcraft_fonts::FontDb;
use wordcraft_layout::{LayoutCache, layout};
use wordcraft_pdf::{PdfOptions, export_layout};
use wordcraft_render::{RenderOptions, render_page};

const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_SIDE: u32 = 3072;

fn scale(width: f32, height: f32) -> Option<f32> {
    // Reject invalid dimensions before WordCraft rounds a raster up to whole
    // pixels. Reserve one pixel for floating point rounding when fitting.
    if ![width, height]
        .iter()
        .all(|side| (1.0..=1_000_000.).contains(side))
    {
        return None;
    }
    Some(3.0_f32.min((MAX_SIDE - 1) as f32 / width.max(height)))
}

/// Use one print layout for the page proof and the optional PDF export.
/// Page responses contain three LE u32s (count, width, height), the original
/// width in points as LE f32, then opaque RGBA8. Zoom uses physical page size.
pub(super) fn render(bytes: &[u8], page: Option<usize>) -> Result<Vec<u8>, String> {
    if bytes.len() > MAX_BYTES || !bytes.starts_with(b"PK\x03\x04") {
        return Err("Invalid DOCX package".into());
    }
    let doc = wordcraft_docx::read(bytes).map_err(|_| "Cannot parse DOCX")?;
    // The global database resolves installed families and missing CJK glyphs
    // from the local font catalog. Only requested faces are loaded into RAM.
    FontDb::global().scan_in_background();
    let pdf = PdfOptions::default();
    let document = layout(&doc, &mut LayoutCache::new(), &pdf.layout_options());
    let count = u32::try_from(document.pages.len()).map_err(|_| "Too many pages")?;
    if count == 0 {
        return Err("Empty document layout".into());
    }
    let Some(index) = page else {
        let bytes = export_layout(&doc, &document, &pdf).map_err(|_| "Cannot create PDF")?;
        if bytes.len() > MAX_BYTES {
            return Err("PDF exceeds output limit".into());
        }
        return Ok(bytes);
    };
    let page = &document.pages[index.min(document.pages.len() - 1)];
    let factor = scale(page.w, page.h).ok_or("Invalid page dimensions")?;
    let options = RenderOptions {
        display: pdf.display_options(),
        baseline_snap: true,
        hinting: true,
        ..Default::default()
    };
    let image = render_page(&doc, page, factor, &options);
    if !(1..=MAX_SIDE).contains(&image.width)
        || !(1..=MAX_SIDE).contains(&image.height)
        || image.pixels.len() != (image.width * image.height * 4) as usize
    {
        return Err("Invalid page raster".into());
    }
    let mut output = Vec::with_capacity(16 + image.pixels.len());
    for field in [count, image.width, image.height, page.w.to_bits()] {
        output.extend_from_slice(&field.to_le_bytes());
    }
    output.extend_from_slice(&image.pixels);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_input_is_not_a_preview_or_a_pdf() {
        for page in [None, Some(0)] {
            let result = render(b"PK\x03\x04confidential", page);
            assert!(result.is_err_and(|error| !error.contains("confidential")));
        }
    }

    #[test]
    fn scales_are_bounded_and_preserve_the_whole_page() {
        assert_eq!(scale(612., 792.), Some(3.));
        assert!(scale(4000., 600.).is_some_and(|s| s * 4000. <= 3072. && s > 0.));
        assert_eq!(scale(f32::INFINITY, 600.), None);
        assert_eq!(scale(600., f32::NAN), None);
        assert_eq!(scale(0., 600.), None);
    }

    #[test]
    fn page_index_clamps_and_payload_matches_header() -> Result<(), String> {
        let package = wordcraft_docx::write(&Default::default()).map_err(|e| e.to_string())?;
        let output = render(&package, Some(usize::MAX))?;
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
        assert!(render(&package, None)?.starts_with(b"%PDF-"));
        Ok(())
    }
}
