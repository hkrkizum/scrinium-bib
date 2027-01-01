//! Draw the scan directly into an opaque RGB buffer. No hidden PDF text layer.
use super::font::metrics;
use ab_glyph_rasterizer::{Point, Rasterizer, point};
use pdf_compare::Result;
use ttf_parser::{Face, OutlineBuilder};

pub(super) const WIDTH: usize = 1800;
pub(super) const HEIGHT: usize = 2400;
const PAPER: [u8; 3] = [250, 249, 243];
const INK: [u8; 3] = [23, 37, 54];

struct Pen {
    coverage: Rasterizer,
    scale: f32,
    origin: Point,
    start: Point,
    last: Point,
}

impl Pen {
    fn pixel(&self, x: f32, y: f32) -> Point {
        point(
            self.origin.x + x * self.scale,
            self.origin.y - y * self.scale,
        )
    }

    fn rgb(&self) -> Vec<u8> {
        let (w, h) = self.coverage.dimensions();
        let mut pixels = Vec::with_capacity(w * h * 3);
        self.coverage.for_each_pixel(|_, alpha| {
            for (base, ink) in PAPER.into_iter().zip(INK) {
                let base = f32::from(base);
                let delta = f32::from(ink) - base;
                pixels.push((base + alpha.min(1.) * delta).round() as u8);
            }
        });
        pixels
    }
}

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = self.pixel(x, y);
        self.last = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let end = self.pixel(x, y);
        self.coverage.draw_line(self.last, end);
        self.last = end;
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let end = self.pixel(x, y);
        self.coverage.draw_quad(self.last, self.pixel(x1, y1), end);
        self.last = end;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let end = self.pixel(x, y);
        self.coverage
            .draw_cubic(self.last, self.pixel(x1, y1), self.pixel(x2, y2), end);
        self.last = end;
    }

    fn close(&mut self) {
        self.coverage.draw_line(self.last, self.start);
        self.last = self.start;
    }
}

/// Reproduce the 36-pixel serif records with a top-left ascender anchor.
pub(super) fn records(face: &Face) -> Result<Vec<u8>> {
    let scale = 36. / f32::from(face.units_per_em());
    let ascent = (f32::from(face.ascender()) * scale).ceil();
    let mut pen = Pen {
        coverage: Rasterizer::new(WIDTH, HEIGHT),
        scale,
        origin: Point::default(),
        start: Point::default(),
        last: Point::default(),
    };
    for row in 0..45 {
        pen.origin = point(86., 82. + (row * 50) as f32 + ascent);
        let text = format!(
            "Record {:02}   A raster facsimile without a text layer.",
            row + 1
        );
        for ch in text.chars() {
            let (id, width) = metrics(face, ch)?;
            if ch != ' ' {
                face.outline_glyph(id, &mut pen)
                    .ok_or("missing scan glyph outline")?;
            }
            pen.origin.x += width * scale;
        }
        if pen.origin.x > WIDTH as f32 {
            return Err("record exceeds scan width".into());
        }
    }
    Ok(pen.rgb())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outlines_use_top_left_coordinates_and_opaque_rgb() {
        let mut pen = Pen {
            coverage: Rasterizer::new(2, 2),
            scale: 0.5,
            origin: point(1., 1.),
            start: Point::default(),
            last: Point::default(),
        };
        pen.move_to(0., 0.);
        pen.line_to(2., 0.);
        pen.line_to(2., 2.);
        pen.line_to(0., 2.);
        pen.close();
        assert_eq!(pen.rgb(), [PAPER, INK, PAPER, PAPER].concat());
    }
}
