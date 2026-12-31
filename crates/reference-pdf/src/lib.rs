//! CPU-only PDF rendering and text layout for the isolated desktop worker.
mod fonts;
mod raster;
mod search;
mod text;
mod types;

#[cfg(test)]
mod tests;

pub use self::search::matched_text;
pub use self::types::{Error, Glyph, MAX_CHARS};
use hayro::RenderCache;
use hayro::hayro_syntax::{LoadPdfError, Pdf, page::Page};

/// Parsed PDF owned by the worker process.
pub struct Document(Pdf);

impl Document {
    /// Parse one in-memory file and validate the page count before advertising it.
    pub fn open(bytes: Vec<u8>) -> Result<Self, Error> {
        if bytes.len() > 256 * 1024 * 1024 {
            return Err(Error::TooLarge);
        }
        let pdf = Pdf::new(bytes).map_err(|e| match e {
            LoadPdfError::Invalid => Error::Damaged,
            LoadPdfError::Decryption(_) => Error::Locked,
        })?;
        match pdf.pages().len() {
            0 => Err(Error::Damaged),
            1..=1_000_000 => Ok(Self(pdf)),
            _ => Err(Error::TooLarge),
        }
    }

    /// Start a reading session with a bounded working set for zoom tiles.
    pub fn reader(&self) -> Reader<'_> {
        Reader {
            pdf: &self.0,
            cache: RenderCache::new(),
            target: None,
        }
    }
}

/// A page renderer that reuses decoded assets for adjacent tiles at one zoom.
pub struct Reader<'a> {
    pdf: &'a Pdf,
    cache: RenderCache<'a>,
    target: Option<(usize, u32, u32)>,
}

impl<'a> Reader<'a> {
    /// Number of addressable pages.
    pub fn count(&self) -> usize {
        self.pdf.pages().len()
    }

    fn page(&self, index: usize) -> Result<&'a Page<'a>, Error> {
        self.pdf.pages().get(index).ok_or(Error::Damaged)
    }

    /// Visible width and height in points after cropping and rotation.
    pub fn dimensions(&self, index: usize) -> Result<(f32, f32), Error> {
        Ok(self.page(index)?.render_dimensions())
    }

    /// Draw the requested [x, y, width, height] region of a scaled page as BGRA.
    pub fn render(
        &mut self,
        index: usize,
        size: (u32, u32),
        crop: [u32; 4],
    ) -> Result<Vec<u8>, Error> {
        let page = self.page(index)?;
        let next = (index, size.0, size.1);
        if self.target != Some(next) {
            self.cache = RenderCache::new();
            self.target = Some(next);
        }
        raster::render(page, &self.cache, size, crop)
    }

    /// Extract one page in reading order, in the coordinate system of the preview.
    pub fn glyphs(&self, index: usize, size: (u32, u32)) -> Result<Vec<Glyph>, Error> {
        if size.0.max(size.1) > u32::from(u16::MAX) {
            return Err(Error::TooLarge);
        }
        if size.0.min(size.1) == 0 {
            return Err(Error::Damaged);
        }
        // Changing zoom must not change inferred separators or overprint
        // detection. Interpret at the index resolution and project cells only.
        let source = self.text_size(index)?;
        let mut glyphs = text::extract(self.page(index)?, source)?;
        for Glyph(_, [left, top, right, bottom]) in &mut glyphs {
            *left = (u32::from(*left) * size.0 / source.0) as u16;
            *top = (u32::from(*top) * size.1 / source.1) as u16;
            *right = (u32::from(*right) * size.0).div_ceil(source.0) as u16;
            *bottom = (u32::from(*bottom) * size.1).div_ceil(source.1) as u16;
        }
        Ok(glyphs)
    }

    /// Scan one page at a time from the requested index, wrapping at most once.
    pub fn find(&self, term: &str, start: usize) -> Result<Option<usize>, Error> {
        if term.trim().is_empty() {
            return Ok(None);
        }
        let count = self.count();
        for index in (start..count).chain(0..start.min(count)) {
            if self.page_matches(term, index)? {
                return Ok(Some(index));
            }
        }
        Ok(None)
    }

    /// Search exactly one page, yielding between pages to the desktop scheduler.
    pub fn page_matches(&self, term: &str, index: usize) -> Result<bool, Error> {
        if term.trim().is_empty() {
            return Ok(false);
        }
        Ok(matched_text(&self.page_text(index)?, term).is_some())
    }

    fn text_size(&self, index: usize) -> Result<(u32, u32), Error> {
        let (w, h) = self.dimensions(index)?;
        let scale = 4096. / w.max(h);
        Ok((
            (w * scale).round().max(1.) as u32,
            (h * scale).round().max(1.) as u32,
        ))
    }

    /// Extract raw selectable text without rasterizing the page. Each scalar
    /// maps to one glyph. A form feed denotes an inferred column boundary.
    pub fn page_text(&self, index: usize) -> Result<String, Error> {
        Ok(text::extract(self.page(index)?, self.text_size(index)?)?
            .into_iter()
            .map(|g| g.0)
            .collect())
    }
}
