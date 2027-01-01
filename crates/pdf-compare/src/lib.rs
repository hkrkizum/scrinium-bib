//! Shared measurement boundaries for the first page of each trusted fixture.
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

pub mod analysis;

/// Propagate failures so the driver cannot silently include a partial sample.
pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Parsed parameters. Parse arguments outside the document-open timer.
pub struct Probe {
    input: PathBuf,
    width: u32,
    count: usize,
    output: PathBuf,
}

/// Drawn code points with ink boxes in output pixels, origin at top left.
#[derive(Default)]
pub struct Text {
    /// Raw extracted text, without normalizing separators or code points.
    pub raw: String,
    boxes: Vec<(char, f64, f64, f64, f64)>,
}

impl Text {
    /// Retain nonempty, finite bounds clipped to the visible page.
    pub fn position(&mut self, ch: char, rect: [f64; 4], (w, h): (u32, u32)) {
        if ch.is_whitespace() || ch.is_control() || !rect.iter().all(|v| v.is_finite()) {
            return;
        }
        let [x0, y0, x1, y1] = rect;
        let left = x0.min(x1).max(0.);
        let top = y0.min(y1).max(0.);
        let right = x0.max(x1).min(f64::from(w));
        let bottom = y0.max(y1).min(f64::from(h));
        if left < right && top < bottom {
            self.boxes.push((ch, left, top, right, bottom));
        }
    }
}

fn check_frame(w: u32, h: u32, actual_w: u32, actual_h: u32, len: usize) -> Result<()> {
    if (w, h) != (actual_w, actual_h) || len != (w * h * 4) as usize {
        return Err("unexpected raster dimensions or buffer length".into());
    }
    Ok(())
}

impl Probe {
    /// Read exactly one input PDF, a pixel width, repeat count and output directory.
    pub fn args() -> Result<Self> {
        Self::parse(std::env::args_os().skip(1).collect())
    }

    fn parse(args: Vec<OsString>) -> Result<Self> {
        let [file, width, repeats, dir] = args.as_slice() else {
            return Err("expected PDF WIDTH ITERATIONS OUTPUT_DIR".into());
        };
        let width = width.to_str().ok_or("invalid width")?.parse()?;
        let count = repeats.to_str().ok_or("invalid count")?.parse()?;
        if !(1..=8192).contains(&width) || !(1..=100).contains(&count) {
            return Err("width or iteration count out of range".into());
        }
        Ok(Self {
            input: file.into(),
            width,
            count,
            output: dir.into(),
        })
    }

    /// Read the same complete file into memory for either engine.
    pub fn read(&self) -> Result<Vec<u8>> {
        Ok(fs::read(&self.input)?)
    }

    /// Measure opening through page lookup, rendering to an owned RGBA buffer,
    /// and the first text pass. Retain only the final frame for RGB export.
    pub fn run(
        self,
        start: Instant,
        (page_w, page_h): (f32, f32),
        mut render: impl FnMut(u32, u32) -> Result<(u32, u32, Vec<u8>)>,
        extract: impl FnOnce(u32, u32) -> Result<Text>,
    ) -> Result<()> {
        let open_us = start.elapsed().as_micros();
        let w = self.width;
        let h = (f64::from(w) * f64::from(page_h) / f64::from(page_w)).round() as u32;
        if page_w <= 0. || !(1..=16384).contains(&h) || w * h > 32_000_000 {
            return Err("unsupported page dimensions".into());
        }

        let mut render_us = Vec::with_capacity(self.count);
        let mut sample = || -> Result<Vec<u8>> {
            let now = Instant::now();
            let (fw, fh, bytes) = render(w, h)?;
            render_us.push(now.elapsed().as_micros());
            check_frame(w, h, fw, fh, bytes.len())?;
            Ok(bytes)
        };
        let mut frame = sample()?;
        let now = Instant::now();
        let text = extract(w, h)?;
        let text_us = now.elapsed().as_micros();
        for _ in 1..self.count {
            drop(frame);
            frame = sample()?;
        }

        // Compact the last opaque frame in place. Avoid an extra image allocation
        // in the driver's peak RSS measurement.
        for pixel in 0..(w * h) as usize {
            let offset = pixel * 4;
            if frame[offset + 3] != 255 {
                return Err("expected an opaque raster".into());
            }
            frame.copy_within(offset..offset + 3, pixel * 3);
        }
        frame.truncate((w * h * 3) as usize);
        fs::write(self.output.join("page.rgb"), frame)?;
        fs::write(self.output.join("text.txt"), text.raw)?;
        fs::write(
            self.output.join("positions.json"),
            serde_json::to_vec(&text.boxes)?,
        )?;
        let result = serde_json::json!({
            "width": w, "height": h, "open_us": open_us,
            "render_us": render_us, "text_us": text_us, "positions": text.boxes.len()
        });
        println!("{result}");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_samples_have_identical_dimensions_and_pixel_counts() {
        assert!(check_frame(4, 5, 4, 5, 80).is_ok());
        assert!(check_frame(4, 5, 4, 5, 79).is_err());
        assert!(check_frame(4, 5, 5, 4, 80).is_err());
    }

    #[test]
    fn rejects_bad_arguments_before_opening_the_file() {
        let args = |w, n| Probe::parse(["doc.pdf", w, n, "out"].map(OsString::from).to_vec());
        assert!(args("1200", "3").is_ok());
        assert!(args("0", "2").is_err());
        assert!(args("1200", "0").is_err());
        assert!(args("8193", "1").is_err());
        assert!(args("1200", "101").is_err());
        assert!(args("1200", "-1").is_err());
        assert!(Probe::parse(Vec::new()).is_err());
    }

    #[test]
    fn clip_sort_and_filter_boxes() {
        let mut text = Text::default();
        text.position('A', [30., 21., -1., 20.], (28, 30));
        text.position('B', [30., 21., 29., 20.], (28, 30));
        text.position('C', [f64::NAN, 1., 5., 2.], (28, 30));
        text.position(' ', [1., 1., 5., 2.], (28, 30));
        assert_eq!(text.boxes, [('A', 0., 20., 28., 21.)]);
    }

    #[test]
    fn does_not_collapse_equal_boxes_for_ligature_components() {
        let mut text = Text::default();
        for ch in "ff".chars() {
            text.position(ch, [10., 12., 19., 28.], (20, 30));
        }
        assert_eq!(text.boxes, [('f', 10., 12., 19., 28.); 2]);
    }

    #[test]
    fn rejects_invalid_page_geometry_before_rendering() -> Result<()> {
        for size in [(600., 800.), (0., 800.), (600., f32::NAN)] {
            let probe = Probe::parse(["doc.pdf", "8192", "1", "out"].map(OsString::from).to_vec())?;
            let mut called = false;
            let result = probe.run(
                Instant::now(),
                size,
                |_, _| {
                    called = true;
                    Err("unexpected render".into())
                },
                |_, _| Ok(Text::default()),
            );
            assert!(result.is_err());
            assert!(!called);
        }
        Ok(())
    }
}
