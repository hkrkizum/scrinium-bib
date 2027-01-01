//! Read a bounded rectangle from the Xvfb framebuffer without a screen-capture process.
use crate::{driver::Desktop, environment::Result};
use std::{
    cell::RefCell,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

/// XWD ZPixmap attached to the current application window.
pub(crate) struct Frame {
    source: RefCell<File>,
    offset: u64,
    width: usize,
    height: usize,
    stride: u64,
}

impl Frame {
    /// Locate the application in the software display at measurement start.
    pub(crate) fn attach(d: &Desktop) -> Result<Self> {
        let geometry = d.xdo(&["getwindowgeometry", "--shell", &d.window()?])?;
        let coordinate = |key: &str| -> Result<usize> {
            Ok(geometry
                .lines()
                .find_map(|line| line.strip_prefix(key))
                .ok_or("missing window coordinate")?
                .parse()?)
        };
        Self::open(
            &d.home().join("Xvfb_screen0"),
            coordinate("X=")?,
            coordinate("Y=")?,
        )
    }

    /// Read the fixed dwm monocle client below its 20-pixel bar and 1-pixel border.
    pub(crate) fn monocle(d: &Desktop) -> Result<Self> {
        Self::open(&d.home().join("Xvfb_screen0"), 1, 20)
    }

    fn open(path: &Path, x: usize, y: usize) -> Result<Self> {
        let mut source = File::open(path)?;
        let mut bytes = [0; 100];
        source.read_exact(&mut bytes)?;
        let fields = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_be_bytes(*b))
            .collect::<Vec<_>>();
        if fields[1..4] != [7, 2, 24] || fields[7] != 0 || fields[11] != 32 {
            return Err("unsupported Xvfb pixel layout".into());
        }
        let width = usize::try_from(fields[4])?;
        let height = usize::try_from(fields[5])?;
        let stride = u64::from(fields[12]);
        let header = u64::from(fields[0]) + 12 * u64::from(fields[19]);
        if width > 16384
            || height > 16384
            || x >= width
            || y >= height
            || stride < 4 * width as u64
            || header < 100
            || header + stride * height as u64 > source.metadata()?.len()
        {
            return Err("invalid or truncated Xvfb geometry".into());
        }
        Ok(Self {
            source: RefCell::new(source),
            offset: header + stride * y as u64 + 4 * x as u64,
            width: width - x,
            height: height - y,
            stride,
        })
    }

    /// Read only the requested lines and convert BGRX into packed RGB.
    pub(crate) fn pixels(&self, x: usize, y: usize, w: usize, h: usize) -> Result<Vec<u8>> {
        if w == 0 || h == 0 || x.saturating_add(w) > self.width || y.saturating_add(h) > self.height
        {
            return Err("framebuffer region outside display".into());
        }
        let mut source = self.source.borrow_mut();
        let mut line = vec![0; 4 * w];
        let mut rgb = Vec::with_capacity(w * h * 3);
        let start = self.offset + self.stride * y as u64 + 4 * x as u64;
        for row in 0..h {
            source.seek(SeekFrom::Start(start + self.stride * row as u64))?;
            source.read_exact(&mut line)?;
            for [b, g, r, _] in line.as_chunks::<4>().0 {
                rgb.extend([r, g, b]);
            }
        }
        Ok(rgb)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn reject_bad_header_and_translate_blue_first_pixels() -> Result {
        let mut file = tempfile::NamedTempFile::new()?;
        let mut fields = [0_u32; 25];
        fields[..6].copy_from_slice(&[100, 7, 2, 24, 2, 1]);
        fields[11] = 32;
        fields[12] = 8;
        for field in fields {
            file.write_all(&field.to_be_bytes())?;
        }
        file.write_all(&[3, 2, 1, 0, 6, 5, 4, 0])?;
        let frame = Frame::open(file.path(), 0, 0)?;
        assert_eq!(frame.pixels(0, 0, 2, 1)?, [1, 2, 3, 4, 5, 6]);
        assert!(frame.pixels(1, 0, 2, 1).is_err());
        file.as_file_mut().rewind()?;
        file.write_all(&[0; 100])?;
        assert!(Frame::open(file.path(), 0, 0).is_err());
        Ok(())
    }
}
