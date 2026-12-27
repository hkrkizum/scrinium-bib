//! CPU-only PDF rendering and text layout for the isolated desktop worker.
mod fonts;
mod raster;
mod search;
mod text;

#[cfg(test)]
mod tests;

use self::fonts::settings;
pub use self::search::matched_text;
use hayro::RenderCache;
use hayro::hayro_syntax::{LoadPdfError, Pdf, page::Page};

/// Maximum Unicode scalars per page, including inferred separators.
pub const MAX_CHARS: usize = 100_000;

/// One Unicode scalar and its selection rectangle in top-left device coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Glyph(pub char, pub [u16; 4]);

/// Failures communicated to the desktop without exposing document contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Malformed PDF, page, or geometry.
    Damaged,
    /// A configured resource limit was exceeded.
    TooLarge,
    /// Password-protected or unsupported encryption.
    Locked,
}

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
        text::extract(self.page(index)?, size)
    }

    /// Scan one page at a time from the requested index, wrapping at most once.
    pub fn find(&self, term: &str, start: usize) -> Result<Option<usize>, Error> {
        if term.trim().is_empty() {
            return Ok(None);
        }
        let count = self.count();
        for index in (start..count).chain(0..start.min(count)) {
            let (w, h) = self.dimensions(index)?;
            let scale = 4096. / w.max(h);
            let size = (
                (w * scale).round().max(1.) as u32,
                (h * scale).round().max(1.) as u32,
            );
            let text = self
                .glyphs(index, size)?
                .into_iter()
                .map(|g| g.0)
                .collect::<String>();
            if matched_text(&text, term).is_some() {
                return Ok(Some(index));
            }
        }
        Ok(None)
    }
}
