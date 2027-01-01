use crate::types::{Error, Glyph, MAX_CHARS};
use hayro::kurbo::{Affine, Point, Rect, Vec2};
use unicode_normalization::char::is_combining_mark;

// Hayro normalizes outlines and advances to 1000 units per em.
const EM: f64 = 1000.;

#[derive(Clone, Copy)]
pub(super) struct Position {
    origin: Point,
    advance: Vec2,
    em: Vec2,
}

impl Position {
    pub(super) fn new(transform: Affine, vertical: bool, width: Option<f32>) -> Self {
        let [a, b, c, d, x, y] = transform.as_coeffs();
        let horizontal = Vec2::new(a, b);
        let em = -Vec2::new(c, d) * EM;
        // Vertical CIDs report a zero horizontal advance. Their transforms
        // already include the origin displacement from the vertical metrics.
        if vertical {
            return Self {
                origin: Point::new(x, y) + horizontal * (0.8 * EM) - em * 0.8,
                advance: em,
                em: horizontal * EM,
            };
        }
        let width = width.filter(|w| w.is_finite() && *w > 0.).unwrap_or(500.);
        Self {
            origin: Point::new(x, y),
            advance: horizontal * f64::from(width),
            em,
        }
    }

    fn separator(
        self,
        next: Self,
        pending: Option<(Glyph, Vec2)>,
        viewport: Rect,
    ) -> Option<Glyph> {
        let axis = self.advance.normalize();
        let step = next.origin - self.origin;
        let height = self.em.hypot().max(next.em.hypot());
        let gap = (step - self.advance).dot(axis);
        // Multiple explicit spaces can exceed an em. Only the distance not
        // covered by their advances is evidence of a column gutter.
        let padding = pending.map_or(0., |(_, advance)| advance.dot(axis).max(0.));
        if gap - padding > height
            && (step.cross(axis).abs() <= 0.55 * height
                || step.dot(self.em.normalize()) < -0.8 * height)
        {
            return Some(Glyph('\u{c}', [0; 4]));
        }
        // Measure across and along the writing direction, including rotated pages.
        // A superscript can rise almost half an em without starting a new line.
        if axis.dot(next.advance.normalize()) < 0.8
            || step.cross(axis).abs() > 0.55 * height
            || step.dot(axis) < -0.8 * height
        {
            return Some(Glyph('\n', [0; 4]));
        }
        // Preserve explicit spaces. A gap larger than typical kerning needs a word separator.
        if pending.is_some() || gap <= 0.13 * height {
            return pending.map(|(glyph, _)| glyph);
        }
        let space = Self {
            origin: self.origin + self.advance,
            advance: axis * gap,
            em: self.em,
        };
        Some(Glyph(' ', space.bounds(viewport).unwrap_or_default()))
    }

    // Advance cells are selectable even for spaces, narrow punctuation and
    // Type 3 fonts without an accessible outline. Split ligatures along the run.
    fn bounds(self, viewport: Rect) -> Option<[u16; 4]> {
        let top = self.origin - self.em * 0.8;
        let cell = Rect::from_points(top, top + self.em)
            .union(Rect::from_points(
                top + self.advance,
                top + self.advance + self.em,
            ))
            .intersect(viewport);
        if cell.width() <= 0. || cell.height() <= 0. {
            return None;
        }
        Some([
            cell.x0.floor() as u16,
            cell.y0.floor() as u16,
            cell.x1.ceil() as u16,
            cell.y1.ceil() as u16,
        ])
    }
}

pub(super) struct Layout {
    pub(super) glyphs: Vec<Glyph>,
    viewport: Rect,
    previous: Option<Position>,
    last_run_end: Option<Position>,
    pending_space: Option<(Glyph, Vec2)>,
}

impl Layout {
    pub(super) fn new((w, h): (u32, u32)) -> Self {
        Self {
            glyphs: Vec::new(),
            viewport: Rect::new(0., 0., f64::from(w), f64::from(h)),
            previous: None,
            last_run_end: None,
            pending_space: None,
        }
    }

    pub(super) fn push(&mut self, text: &str, position: Position) -> Result<(), Error> {
        if !position.origin.is_finite()
            || !position.advance.is_finite()
            || !position.em.is_finite()
            || position.advance.hypot() == 0.
            || position.em.hypot() == 0.
        {
            return Ok(());
        }
        if text.len() > MAX_CHARS * 4 {
            return Err(Error::TooLarge);
        }
        let count = text
            .chars()
            .filter(|&ch| !is_combining_mark(ch))
            .count()
            .max(1);
        let mut part = position;
        part.advance /= count as f64;
        for ch in text.chars() {
            if is_combining_mark(ch)
                && position.bounds(self.viewport).is_some()
                && let Some(&Glyph(_, bounds)) = self.glyphs.last()
            {
                self.append(Glyph(ch, bounds))?;
                continue;
            }
            if let Some(bounds) = part.bounds(self.viewport) {
                self.place(Glyph(ch, bounds), part)?;
            }
            part.origin += part.advance;
        }
        Ok(())
    }

    fn place(&mut self, glyph: Glyph, position: Position) -> Result<(), Error> {
        if glyph.0.is_whitespace() {
            let prior = self
                .pending_space
                .map_or(Vec2::ZERO, |(_, advance)| advance);
            self.pending_space = Some((glyph, prior + position.advance));
        } else if !glyph.0.is_control() {
            if let Some(previous) = self.previous
                && let Some(separator) =
                    previous.separator(position, self.pending_space, self.viewport)
            {
                self.append(separator)?;
            }
            self.pending_space = None;
            self.append(glyph)?;
            self.previous = Some(position);
        }
        Ok(())
    }

    fn append(&mut self, glyph: Glyph) -> Result<(), Error> {
        if self.glyphs.len() >= MAX_CHARS {
            return Err(Error::TooLarge);
        }
        self.glyphs.push(glyph);
        Ok(())
    }

    // Hayro calls the device twice for fill-and-stroke text. Some producers
    // also overprint a run at a small offset to simulate bold type.
    pub(super) fn finish_run(&mut self, start: usize) {
        let last = self.last_run_end;
        self.last_run_end = self.previous;
        let (Some(last), Some(current)) = (last, self.previous) else {
            return;
        };
        // Compare unrounded coordinates first. At small sizes two distinct
        // adjacent characters can otherwise round to the same pixel.
        if (last.origin - current.origin).hypot() > 0.05 * current.em.hypot() {
            return;
        }
        let (before, after) = self.glyphs.split_at(start);
        let run = if let [first, rest @ ..] = after
            && first.0.is_whitespace()
        {
            rest
        } else {
            after
        };
        if run.len() <= before.len()
            && before[before.len() - run.len()..]
                .iter()
                .zip(run)
                .all(|(a, b)| a.0 == b.0 && a.1.iter().zip(b.1).all(|(&x, y)| x.abs_diff(y) <= 1))
        {
            self.glyphs.truncate(start);
        }
    }
}
