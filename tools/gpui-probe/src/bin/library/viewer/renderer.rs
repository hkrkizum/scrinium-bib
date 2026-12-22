//! One renderer process per open PDF. Only raster bytes, plain text and
//! page-local glyph bounds go to GPUI.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use pdfium_render::prelude::*;
use serde::{Deserialize, Serialize};

use super::tiles::Tile;
use super::{MAX_PIXELS, RenderTarget, pixel_size, preview_size, selection::Glyph};

fn draw_tile(page: &PdfPage<'_>, tile: Tile) -> Result<Vec<u8>, Failure> {
    let (w, h) = tile.size().ok_or(Failure::TooLarge)?;
    let mut bitmap = PdfBitmap::empty(w as i32, h as i32, PdfBitmapFormat::BGRA)?;
    // PDFium clips at the destination bitmap border. Preserve the same
    // full-page transform for every tile, including rotation and form data.
    let config = PdfRenderConfig::new()
        .set_fixed_size(tile.page_width as i32, tile.page_height as i32)
        .set_origin(-(tile.x as i32), -(tile.y as i32))
        .set_reverse_byte_order(false);
    page.render_into_bitmap_with_config(&mut bitmap, &config)?;
    let pixels = bitmap.as_raw_bytes();
    if pixels.len() != raster_bytes(w, h, &[])? {
        return Err(Failure::Damaged);
    }
    Ok(pixels)
}

const MAX_FILE: u64 = 256 * 1024 * 1024;
const MAX_CHARS: i32 = 100_000;
const MAX_FRAME: usize = 4_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Failure {
    Missing,
    TooLarge,
    Engine,
    Locked,
    Damaged,
    Stopped,
}

impl From<io::Error> for Failure {
    fn from(_: io::Error) -> Self {
        Self::Stopped
    }
}

impl From<PdfiumError> for Failure {
    fn from(e: PdfiumError) -> Self {
        match e {
            PdfiumError::PdfiumLibraryInternalError(
                PdfiumInternalError::PasswordError | PdfiumInternalError::SecurityError,
            ) => Self::Locked,
            _ => Self::Damaged,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) enum Request {
    Tile {
        index: usize,
        tile: Tile,
    },
    Page {
        index: usize,
        #[serde(flatten)]
        target: RenderTarget,
    },
    Find {
        term: String,
        start: usize,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) enum Reply {
    Tile(Tile),
    Ready(usize),
    Image {
        width: u32,
        height: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        glyph_size: Option<(u32, u32)>,
        text: String,
        glyphs: Vec<Glyph>,
    },
    Found(Option<usize>),
    Failed(Failure),
}

fn send(out: &mut impl Write, data: &impl Serialize) -> Result<(), Failure> {
    let bytes = serde_json::to_vec(data).map_err(|_| Failure::Stopped)?;
    if bytes.len() > MAX_FRAME {
        return Err(Failure::TooLarge);
    }
    out.write_all(&(bytes.len() as u32).to_le_bytes())?;
    out.write_all(&bytes)?;
    out.flush()?;
    Ok(())
}

fn receive<T: serde::de::DeserializeOwned>(input: &mut impl Read) -> Result<T, Failure> {
    let mut len = [0; 4];
    input.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(Failure::TooLarge);
    }
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(|_| Failure::Stopped)
}

fn page_text<'a>(page: &'a PdfPage<'a>) -> Result<PdfPageText<'a>, Failure> {
    let text = page.text()?;
    if !(0..=MAX_CHARS).contains(&text.len()) {
        return Err(Failure::TooLarge);
    }
    Ok(text)
}

fn glyphs(
    page: &PdfPage<'_>,
    text: &PdfPageText<'_>,
    config: &PdfRenderConfig,
    w: u32,
    h: u32,
) -> Vec<Glyph> {
    // Let PDFium account for the page crop, orientation and inverted y axis.
    // Keep generated spaces and line breaks even when they have no ink.
    let normalize = |rect: PdfRect| {
        let (x1, y1) = page
            .points_to_pixels(rect.left(), rect.top(), config)
            .ok()?;
        let (x2, y2) = page
            .points_to_pixels(rect.right(), rect.bottom(), config)
            .ok()?;
        let left = x1.min(x2).max(0);
        let top = y1.min(y2).max(0);
        let right = x1.max(x2).min(w as i32);
        let bottom = y1.max(y2).min(h as i32);
        (left < right && top < bottom).then_some([
            left as u16,
            top as u16,
            right as u16,
            bottom as u16,
        ])
    };
    text.chars()
        .iter()
        .filter_map(|glyph| {
            let ch = glyph.unicode_char()?;
            if matches!(ch, '\r' | '\n' | '\t') {
                return Some(Glyph(ch, [0; 4]));
            }
            if ch.is_control() {
                return None;
            }
            let bounds = glyph
                .loose_bounds()
                .ok()
                .and_then(normalize)
                .or_else(|| glyph.tight_bounds().ok().and_then(normalize))
                .or_else(|| ch.is_whitespace().then_some([0; 4]))?;
            Some(Glyph(ch, bounds))
        })
        .collect()
}

fn process(document: &PdfDocument<'_>, request: Request) -> Result<(Reply, Vec<u8>), Failure> {
    match request {
        Request::Tile { index, tile } => {
            let page = document
                .pages()
                .get(i32::try_from(index).map_err(|_| Failure::Damaged)?)?;
            Ok((Reply::Tile(tile), draw_tile(&page, tile)?))
        }
        Request::Page { index, target } => {
            let page = document.pages().get(index as i32)?;
            let (gw, gh) = pixel_size(page.width().value, page.height().value, target)
                .ok_or(Failure::TooLarge)?;
            let (w, h) = preview_size(gw, gh, target);
            let config = PdfRenderConfig::new()
                .set_fixed_size(w as i32, h as i32)
                .set_reverse_byte_order(false);
            let bitmap = page.render_with_config(&config)?;
            let pixels = bitmap.as_raw_bytes();
            if pixels.len() != (w * h * 4) as usize {
                return Err(Failure::Damaged);
            }
            let text = page_text(&page)?;
            // Retain the original page geometry for hit testing and selection.
            // A second config maps glyphs without rendering another bitmap.
            let geometry = config.set_fixed_size(gw as i32, gh as i32);
            Ok((
                Reply::Image {
                    width: w,
                    height: h,
                    glyph_size: ((gw, gh) != (w, h)).then_some((gw, gh)),
                    text: text.all(),
                    glyphs: glyphs(&page, &text, &geometry, gw, gh),
                },
                pixels,
            ))
        }
        Request::Find { term, start } => {
            let term = term.to_lowercase();
            let count = document.pages().len() as usize;
            for index in (start..count).chain(0..start.min(count)) {
                let page = document.pages().get(index as i32)?;
                if page_text(&page)?.all().to_lowercase().contains(&term) {
                    return Ok((Reply::Found(Some(index)), Vec::new()));
                }
            }
            Ok((Reply::Found(None), Vec::new()))
        }
    }
}

fn library_path() -> Result<PathBuf, Failure> {
    let exe = std::env::current_exe()?;
    Ok(exe
        .parent()
        .ok_or(Failure::Engine)?
        .join("pdfium")
        .join(Pdfium::pdfium_platform_library_name()))
}

fn serve(input: &mut impl Read, output: &mut impl Write) -> Result<(), Failure> {
    let len = receive::<u64>(input)?;
    if len > MAX_FILE {
        return Err(Failure::TooLarge);
    }
    let mut bytes = vec![0; len as usize];
    input.read_exact(&mut bytes)?;
    let engine =
        Pdfium::new(Pdfium::bind_to_library(library_path()?).map_err(|_| Failure::Engine)?);
    let document = engine.load_pdf_from_byte_vec(bytes, None)?;
    let count = document.pages().len();
    if count <= 0 {
        return Err(Failure::Damaged);
    }
    send(output, &Reply::Ready(count as usize))?;
    loop {
        let request = receive(input)?;
        let (reply, pixels) = process(&document, request)?;
        send(output, &reply)?;
        output.write_all(&pixels)?;
        output.flush()?;
    }
}

pub(super) fn child_main() {
    let mut output = io::stdout().lock();
    if let Err(error) = serve(&mut io::stdin().lock(), &mut output) {
        // The reader may already have closed the window.
        let _ = send(&mut output, &Reply::Failed(error));
    }
}

#[derive(Default, Clone)]
pub(super) struct Process(Arc<Mutex<Option<Child>>>);

impl Process {
    pub(super) fn stop(&self) {
        if let Ok(mut guard) = self.0.lock()
            && let Some(mut child) = guard.take()
        {
            // A crashed renderer has already exited. Reap it in either case.
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub(super) struct Session {
    pub count: usize,
    input: std::process::ChildStdin,
    output: std::process::ChildStdout,
}

// Validate both layers before passing worker-provided geometry to GPUI.
fn raster_bytes(width: u32, height: u32, glyphs: &[Glyph]) -> Result<usize, Failure> {
    let area = width
        .checked_mul(height)
        .filter(|n| *n > 0 && *n <= MAX_PIXELS)
        .ok_or(Failure::TooLarge)?;
    if glyphs.len() > MAX_CHARS as usize {
        return Err(Failure::TooLarge);
    }
    for Glyph(ch, [left, top, right, bottom]) in glyphs.iter().copied() {
        if ch.is_whitespace() && [left, top, right, bottom] == [0; 4] {
            continue;
        }
        if left >= right || top >= bottom || right as u32 > width || bottom as u32 > height {
            return Err(Failure::Damaged);
        }
    }
    Ok((area * 4) as usize)
}

impl Session {
    pub(super) fn start(path: &Path, process: &Process) -> Result<Self, Failure> {
        let file = std::fs::File::open(path).map_err(|_| Failure::Missing)?;
        let stat = file.metadata()?;
        if !stat.is_file() || stat.len() > MAX_FILE {
            return Err(Failure::TooLarge);
        }
        let mut child = Command::new(std::env::current_exe()?)
            .arg("--pdf-render-worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut input = child.stdin.take().ok_or(Failure::Stopped)?;
        let mut output = child.stdout.take().ok_or(Failure::Stopped)?;
        *process.0.lock().map_err(|_| Failure::Stopped)? = Some(child);
        send(&mut input, &stat.len())?;
        if io::copy(&mut file.take(stat.len()), &mut input)? != stat.len() {
            return Err(Failure::Damaged);
        }
        input.flush()?;
        match receive(&mut output)? {
            Reply::Ready(count @ 1..=1_000_000) => Ok(Self {
                count,
                input,
                output,
            }),
            Reply::Failed(error) => Err(error),
            _ => Err(Failure::TooLarge),
        }
    }

    pub(super) fn request(
        &mut self,
        request: Request,
        reserve: impl FnOnce(usize) -> super::PixelBuffer,
    ) -> Result<(Reply, Vec<u8>), Failure> {
        send(&mut self.input, &request)?;
        let reply = receive(&mut self.output)?;
        let bytes = match (&request, &reply) {
            (Request::Tile { tile, .. }, Reply::Tile(returned)) if tile == returned => {
                let (width, height) = tile.size().ok_or(Failure::TooLarge)?;
                raster_bytes(width, height, &[])?
            }
            (
                Request::Page { target, .. },
                Reply::Image {
                    width,
                    height,
                    glyph_size,
                    glyphs,
                    ..
                },
            ) => {
                if let Some((gw, gh)) = *glyph_size {
                    raster_bytes(gw, gh, glyphs)?;
                    if preview_size(gw, gh, *target) != (*width, *height) {
                        return Err(Failure::Damaged);
                    }
                    raster_bytes(*width, *height, &[])?
                } else {
                    raster_bytes(*width, *height, glyphs)?
                }
            }
            (Request::Find { .. }, Reply::Found(_)) => return Ok((reply, Vec::new())),
            (_, Reply::Failed(error)) => return Err(*error),
            _ => return Err(Failure::Damaged),
        };
        let mut pixels = reserve(bytes)?;
        pixels.resize(bytes, 0);
        self.output.read_exact(&mut pixels)?;
        Ok((reply, pixels))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_pdf() -> Vec<u8> {
        let mut bytes = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 12 0 R] /Count 4 /MediaBox [0 0 300 400] /Resources << /Font << /F 6 0 R /J 10 0 R >> >> >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /Contents 8 0 R >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /Contents 9 0 R >>".to_string(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
            stream("BT /F 23 Tf 35 245 Td (First page) Tj ET"),
            stream("1 0 0 rg 0 0 300 400 re f"),
            stream("BT /J 26 Tf 40 210 Td <65E5672C8A9E> Tj ET"),
            "<< /Type /Font /Subtype /Type0 /BaseFont /HeiseiKakuGo-W5 /Encoding /UniJIS-UTF16-H /DescendantFonts [11 0 R] >>".to_string(),
            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /HeiseiKakuGo-W5 /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 6 >> >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /CropBox [10 20 290 370] /Rotate 90 /Contents 7 0 R >>".to_string(),
        ];
        for (id, obj) in objects.iter().enumerate() {
            offsets.push(bytes.len());
            bytes.extend(format!("{} 0 obj\n{obj}\nendobj\n", id + 1).as_bytes());
        }
        let position = bytes.len();
        let count = offsets.len() + 1;
        bytes.extend(format!("xref\n0 {count}\n0000000000 65535 f \n").as_bytes());
        for offset in offsets {
            bytes.extend(format!("{offset:010} 00000 n \n").as_bytes());
        }
        bytes.extend(
            format!("trailer << /Size {count} /Root 1 0 R >>\nstartxref\n{position}\n%%EOF\n")
                .as_bytes(),
        );
        bytes
    }

    fn stream(data: &str) -> String {
        format!("<< /Length {} >>\nstream\n{data}\nendstream", data.len())
    }

    #[test]
    fn page_requests_keep_width_only_clients_and_round_trip_height() -> Result<(), Failure> {
        let legacy = serde_json::from_str::<Request>(r#"{"Page":{"index":0,"width":120}}"#)
            .map_err(|_| Failure::Damaged)?;
        assert!(matches!(
            legacy,
            Request::Page {
                index: 0,
                target: RenderTarget {
                    width: 120,
                    max_height: None
                }
            }
        ));
        let target = RenderTarget {
            width: 1500,
            max_height: Some(900),
        };
        let mut bytes = Vec::new();
        send(&mut bytes, &Request::Page { index: 2, target })?;
        let request = receive::<Request>(&mut bytes.as_slice())?;
        assert!(matches!(request, Request::Page { index: 2, target: value } if value == target));
        Ok(())
    }

    #[test]
    fn malformed_frames_and_excessive_lengths_are_rejected_before_allocating() {
        assert_eq!(
            receive::<usize>(&mut u32::MAX.to_le_bytes().as_slice()),
            Err(Failure::TooLarge)
        );
        assert_eq!(
            receive::<usize>(&mut [32, 0, 0, 0].as_slice()),
            Err(Failure::Stopped)
        );
        assert_eq!(
            raster_bytes(500, 700, &[Glyph('F', [20, 40, 501, 60])]),
            Err(Failure::Damaged)
        );
        assert_eq!(
            raster_bytes(500, 700, &vec![Glyph(' ', [0; 4]); MAX_CHARS as usize + 1]),
            Err(Failure::TooLarge)
        );
        assert_eq!(
            raster_bytes(500, 700, &[Glyph('\n', [0; 4])]),
            Ok(1_400_000)
        );
    }

    #[test]
    #[ignore = "requires the pinned native PDFium build"]
    fn renders_text_graphics_and_japanese_in_a_synthetic_pdf() -> Result<(), Failure> {
        let lib = std::env::var_os("SCRINIUM_TEST_PDFIUM").ok_or(Failure::Engine)?;
        let engine = Pdfium::new(Pdfium::bind_to_library(lib).map_err(|_| Failure::Engine)?);
        let document = engine.load_pdf_from_byte_vec(synthetic_pdf(), None)?;
        verify_tiles(&document)?;
        assert_eq!(document.pages().len(), 4);
        for (index, expected) in ["First page", "", "\u{65e5}\u{672c}\u{8a9e}"]
            .iter()
            .enumerate()
        {
            let (reply, pixels) = process(
                &document,
                Request::Page {
                    index,
                    target: RenderTarget {
                        width: 600,
                        max_height: None,
                    },
                },
            )?;
            let Reply::Image {
                width,
                height,
                glyph_size: None,
                text,
                glyphs,
            } = reply
            else {
                return Err(Failure::Damaged);
            };
            assert_eq!((width, height), (600, 800));
            assert_eq!(text, *expected);
            assert_eq!(glyphs.iter().map(|g| g.0).collect::<String>(), *expected);
            if index == 0 {
                let [left, top, right, bottom] = glyphs[0].1;
                assert!(left <= 78 && right > 78 && top <= 291 && bottom > 291);
            }
            if index == 1 {
                assert_eq!(&pixels[0..4], &[0, 0, 255, 255]);
            } else {
                assert!(pixels.contains(&0));
            }
        }
        let (fitted, pixels) = process(
            &document,
            Request::Page {
                index: 0,
                target: RenderTarget {
                    width: 1000,
                    max_height: Some(400),
                },
            },
        )?;
        let Reply::Image {
            width,
            height,
            glyphs,
            ..
        } = fitted
        else {
            return Err(Failure::Damaged);
        };
        assert_eq!((width, height), (300, 400));
        assert_eq!(raster_bytes(width, height, &glyphs)?, pixels.len());
        let Glyph('F', [left, top, right, bottom]) = glyphs[0] else {
            return Err(Failure::Damaged);
        };
        assert!(left <= 39 && right > 39 && top <= 146 && bottom > 146);

        // A rotated and cropped copy of page one. Verify that the first
        // glyph overlays the visible ink after the page-to-device transform.
        let (reply, pixels) = process(
            &document,
            Request::Page {
                index: 3,
                target: RenderTarget {
                    width: 700,
                    max_height: None,
                },
            },
        )?;
        let Reply::Image {
            width,
            height,
            glyphs,
            ..
        } = reply
        else {
            return Err(Failure::Damaged);
        };
        assert_eq!((width, height), (700, 560));
        let Glyph('F', [left, top, right, bottom]) = glyphs[0] else {
            return Err(Failure::Damaged);
        };
        assert!(left < 470 && 470 < right && top < 60 && 60 < bottom);
        assert!((top..bottom).any(|y| {
            (left..right).any(|x| pixels[(y as usize * width as usize + x as usize) * 4] < 128)
        }));
        let (reply, _) = process(
            &document,
            Request::Find {
                term: "FIRST".into(),
                start: 4,
            },
        )?;
        assert!(matches!(reply, Reply::Found(Some(0))));
        assert!(
            engine
                .load_pdf_from_byte_vec(b"not a pdf".to_vec(), None)
                .is_err()
        );
        Ok(())
    }

    fn verify_tiles(document: &PdfDocument<'_>) -> Result<(), Failure> {
        let target = RenderTarget {
            width: 4096,
            max_height: None,
        };
        let (reply, preview) = process(document, Request::Page { index: 0, target })?;
        let Reply::Image {
            width,
            height,
            glyph_size: Some((gw, gh)),
            glyphs,
            ..
        } = reply
        else {
            return Err(Failure::Damaged);
        };
        assert_eq!((width, height), (gw.div_ceil(2), gh.div_ceil(2)));
        assert_eq!(preview.len(), raster_bytes(width, height, &[])?);
        assert!(raster_bytes(gw, gh, &glyphs)? > 3 * preview.len());
        let Glyph('F', [left, top, right, bottom]) = glyphs[0] else {
            return Err(Failure::Damaged);
        };
        // Selection stays at the original resolution, even with a smaller preview.
        let x = (78 * gw / 600) as u16;
        let y = (291 * gh / 800) as u16;
        assert!(left <= x && x < right && top <= y && y < bottom);

        // A clipped render must reproduce page ink after crop and rotation.
        let rotated = document.pages().get(3)?;
        let tile = Tile {
            page_width: 2100,
            page_height: 1680,
            x: 1000,
            y: 0,
        };
        let tile_pixels = draw_tile(&rotated, tile)?;
        assert_eq!(tile_pixels.len(), 1000 * 1000 * 4);
        let reference = rotated
            .render_with_config(
                &PdfRenderConfig::new()
                    .set_fixed_size(2100, 1680)
                    .set_reverse_byte_order(false),
            )?
            .as_raw_bytes();
        // A translated matrix can round an antialiased edge differently.
        // Measure the difference against the ink, excluding blank margins.
        let mut ink = 0u64;
        let mut error = 0u64;
        for y in 0..1000 {
            let from = (y * 2100 + 1000) * 4;
            for x in 0..1000 {
                let expected = reference[from + 4 * x];
                let actual = tile_pixels[y * 4000 + 4 * x];
                ink += u64::from(255 - expected);
                error += u64::from(actual.abs_diff(expected));
            }
        }
        assert!(
            ink > 0 && error * 100 < ink,
            "ink {ink}, difference {error}"
        );
        // At 2x display scale this would require over 89 million pixels
        // for the entire page. Only the visible tile should be allocated.
        let page = document.pages().get(0)?;
        let pixels = draw_tile(
            &page,
            Tile {
                page_width: 8192,
                page_height: 10923,
                x: 1000,
                y: 4000,
            },
        )?;
        assert_eq!(pixels.len(), 1000 * 1000 * 4);
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[0] < 128));
        Ok(())
    }
}
