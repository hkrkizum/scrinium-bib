//! PDFium comparison worker using the same native build as the viewer.
use pdf_compare::{Probe, Result, Text};
use pdfium_render::prelude::{PdfColor, PdfRenderConfig, Pdfium};
use std::time::Instant;

fn main() -> Result<()> {
    let probe = Probe::args()?;
    let library = std::env::var_os("SCRINIUM_TEST_PDFIUM").ok_or("set SCRINIUM_TEST_PDFIUM")?;
    let start = Instant::now();
    let data = probe.read()?;
    let engine = Pdfium::new(Pdfium::bind_to_library(library)?);
    let document = engine.load_pdf_from_byte_vec(data, None)?;
    let page = document.pages().get(0)?;
    let size = (page.width().value, page.height().value);
    let config = |w: u32, h: u32| {
        PdfRenderConfig::new()
            .set_fixed_size(w as i32, h as i32)
            .set_reverse_byte_order(true)
            .set_clear_color(PdfColor::WHITE)
    };

    probe.run(
        start,
        size,
        |w, h| {
            let bitmap = page.render_with_config(&config(w, h))?;
            Ok((
                bitmap.width().try_into()?,
                bitmap.height().try_into()?,
                bitmap.as_raw_bytes(),
            ))
        },
        |w, h| {
            let geometry = config(w, h);
            let source = page.text()?;
            let mut text = Text::default();
            text.raw = source.all();
            for glyph in source.chars().iter() {
                // Compare ink bounds with Hayro's glyph outlines. The viewer instead
                // prefers looser hit targets when selecting text interactively.
                if let Some(ch) = glyph.unicode_char()
                    && !ch.is_whitespace()
                    && let Ok(rect) = glyph.tight_bounds()
                {
                    let (x0, y0) = page.points_to_pixels(rect.left(), rect.top(), &geometry)?;
                    let (x1, y1) = page.points_to_pixels(rect.right(), rect.bottom(), &geometry)?;
                    text.position(ch, [x0, y0, x1, y1].map(f64::from), (w, h));
                }
            }
            Ok(text)
        },
    )
}
