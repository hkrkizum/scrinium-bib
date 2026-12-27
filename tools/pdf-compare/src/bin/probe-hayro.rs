//! Hayro comparison worker. Extract raw glyphs in content-stream order.
use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
};
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::{Affine, BezPath, Rect, Shape};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use pdf_compare::{Probe, Result, Text};
use std::time::Instant;

// Hayro truncates floating dimensions to whole pixels. Adjust a rounded
// quotient by one ULP only if truncation would drop the last row or column.
fn scale(pixels: u32, points: f32) -> f32 {
    let ratio = pixels as f32 / points;
    if ratio * points < pixels as f32 {
        ratio.next_up()
    } else {
        ratio
    }
}

fn main() -> Result<()> {
    let probe = Probe::args()?;
    let start = Instant::now();
    let document = Pdf::new(probe.read()?).map_err(|e| format!("{e:?}"))?;
    let page = document.pages().first().ok_or("no pages")?;
    let size = page.render_dimensions();
    let settings = InterpreterSettings::default();
    let cache = RenderCache::new();
    let pixmap = |w, h| PixmapSettings {
        x_scale: scale(w, size.0),
        y_scale: scale(h, size.1),
        bg_color: WHITE,
    };
    probe.run(
        start,
        size,
        |w, h| {
            let frame = render(
                page,
                &cache,
                &settings,
                &RenderSettings::default(),
                &pixmap(w, h),
            );
            Ok((
                u32::from(frame.width()),
                u32::from(frame.height()),
                frame.data_as_u8_slice().to_vec(),
            ))
        },
        |w, h| {
            let s = pixmap(w, h);
            let transform = Affine::scale_non_uniform(f64::from(s.x_scale), f64::from(s.y_scale))
                * page.initial_transform(true).to_kurbo();
            let viewport = Rect::new(0., 0., f64::from(w), f64::from(h));
            let text_cache = InterpreterCache::new();
            let mut context = Context::new(
                transform,
                viewport,
                &text_cache,
                document.xref(),
                settings.clone(),
            );
            let mut extractor = Extractor {
                size: (w, h),
                text: Text::default(),
            };
            interpret_page(page, &mut context, &mut extractor);
            Ok(extractor.text)
        },
    )
}

struct Extractor {
    size: (u32, u32),
    text: Text,
}

impl Device<'_> for Extractor {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, '_>, props: DrawProps<'_>, _: &DrawMode) {
        for glyph in run.glyphs() {
            let Some(unicode) = glyph.as_unicode() else {
                self.text.raw.push(char::REPLACEMENT_CHARACTER);
                continue;
            };
            let bounds = match &**glyph {
                Glyph::Outline(outline) => Some(
                    (props.transform * glyph.transform())
                        .transform_rect_bbox(outline.outline().bounding_box()),
                ),
                Glyph::Type3(_) => None,
            };
            // A ligature can map to several Unicode scalars with one shared
            // box. Never infer word boundaries or reading order from geometry.
            let mut append = |ch| {
                self.text.raw.push(ch);
                if let Some(r) = bounds {
                    self.text.position(ch, [r.x0, r.y0, r.x1, r.y1], self.size);
                }
            };
            match unicode {
                BfString::Char(ch) => append(ch),
                BfString::String(s) => s.chars().for_each(append),
            }
        }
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

#[cfg(test)]
mod tests {
    use super::scale;

    #[test]
    fn truncated_raster_dimensions_still_match_the_target() {
        for points in [595.22, 595.28, 600., 841.89] {
            for requested in 1..=8192 {
                assert_eq!((scale(requested, points) * points) as u32, requested);
            }
        }
    }
}
