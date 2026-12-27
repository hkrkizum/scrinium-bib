//! Reconstruct the selectable text layer in PDF content-stream order.
use crate::{Error, Glyph};
use hayro::hayro_interpret::font::{Glyph as FontGlyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, SoftMask, interpret_page,
};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, BezPath, Rect};

mod layout;
use self::layout::{Layout, Position};

#[cfg(test)]
mod tests;

/// Return one selection rectangle per Unicode scalar, including inferred separators.
/// Device coordinates use the same crop box and rotation as the page bitmap.
pub fn extract(page: &Page<'_>, size: (u32, u32)) -> Result<Vec<Glyph>, Error> {
    if size.0.max(size.1) > u32::from(u16::MAX) {
        return Err(Error::TooLarge);
    }
    let (w, h) = page.render_dimensions();
    if size.0.min(size.1) == 0 || !w.is_finite() || !h.is_finite() || w.min(h) <= 0. {
        return Err(Error::Damaged);
    }
    let (width, height) = (f64::from(size.0), f64::from(size.1));
    let scale = Affine::scale_non_uniform(width / f64::from(w), height / f64::from(h));
    let mut ctx = Context::new(
        scale * page.initial_transform(true).to_kurbo(),
        Rect::new(0., 0., width, height),
        &InterpreterCache::new(),
        page.xref(),
        crate::settings(),
    );
    let mut device = TextDevice {
        layout: Layout::new(size),
        error: None,
    };
    interpret_page(page, &mut ctx, &mut device);
    match device.error {
        Some(error) => Err(error),
        None => Ok(device.layout.glyphs),
    }
}

struct TextDevice {
    layout: Layout,
    error: Option<Error>,
}

impl Device<'_> for TextDevice {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, '_>, props: DrawProps<'_>, _: &DrawMode) {
        if self.error.is_some() {
            return;
        }
        let vertical = matches!(run.writing_mode(), WritingMode::Vertical);
        let start = self.layout.glyphs.len();
        for glyph in run.glyphs() {
            let width = match &**glyph {
                FontGlyph::Outline(g) => g.advance_width(),
                FontGlyph::Type3(g) => g.advance_width(),
            };
            let position = Position::new(props.transform * glyph.transform(), vertical, width);
            let unicode = glyph.as_unicode();
            let mut buffer = [0; 4];
            let text = match &unicode {
                Some(BfString::String(s)) => s.as_str(),
                Some(BfString::Char(ch)) => ch.encode_utf8(&mut buffer),
                None => "\u{fffd}",
            };
            if let Err(error) = self.layout.push(text, position) {
                self.error = Some(error);
                return;
            }
        }
        self.layout.finish_run(start);
    }

    fn draw_image(&mut self, _: Image<'_, '_>, _: ImageDrawProps<'_>) {}
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'_>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn pop_clip(&mut self) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'_>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn pop_transparency_group(&mut self) {}
}
