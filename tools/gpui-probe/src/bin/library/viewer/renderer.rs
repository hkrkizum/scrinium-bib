//! One renderer process per open PDF. Only raster bytes and plain text go to GPUI.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use pdfium_render::prelude::*;
use serde::{Deserialize, Serialize};

use super::{MAX_PIXELS, pixel_size};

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
    Page { index: usize, width: u32 },
    Find { term: String, start: usize },
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) enum Reply {
    Ready(usize),
    Image {
        width: u32,
        height: u32,
        text: String,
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

fn page_text(page: &PdfPage<'_>) -> Result<String, Failure> {
    let text = page.text()?;
    if text.len() > MAX_CHARS {
        return Err(Failure::TooLarge);
    }
    Ok(text.all())
}

fn process(document: &PdfDocument<'_>, request: Request) -> Result<(Reply, Vec<u8>), Failure> {
    match request {
        Request::Page { index, width } => {
            let page = document.pages().get(index as i32)?;
            let (w, h) = pixel_size(page.width().value, page.height().value, width)
                .ok_or(Failure::TooLarge)?;
            let bitmap = page.render_with_config(
                &PdfRenderConfig::new()
                    .set_fixed_size(w as i32, h as i32)
                    .set_reverse_byte_order(false),
            )?;
            let pixels = bitmap.as_raw_bytes();
            if pixels.len() != (w * h * 4) as usize {
                return Err(Failure::Damaged);
            }
            let text = page_text(&page)?;
            Ok((
                Reply::Image {
                    width: w,
                    height: h,
                    text,
                },
                pixels,
            ))
        }
        Request::Find { term, start } => {
            let term = term.to_lowercase();
            let count = document.pages().len() as usize;
            for index in (start..count).chain(0..start.min(count)) {
                let page = document.pages().get(index as i32)?;
                if page_text(&page)?.to_lowercase().contains(&term) {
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

    pub(super) fn request(&mut self, request: Request) -> Result<(Reply, Vec<u8>), Failure> {
        send(&mut self.input, &request)?;
        let reply = receive(&mut self.output)?;
        let mut pixels = Vec::new();
        match reply {
            Reply::Image { width, height, .. } => {
                let area = width
                    .checked_mul(height)
                    .filter(|n| *n > 0 && *n <= MAX_PIXELS)
                    .ok_or(Failure::TooLarge)?;
                pixels.resize((area * 4) as usize, 0);
                self.output.read_exact(&mut pixels)?;
            }
            Reply::Failed(error) => return Err(error),
            _ => {}
        }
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
            "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 /MediaBox [0 0 300 400] /Resources << /Font << /F 6 0 R /J 10 0 R >> >> >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /Contents 8 0 R >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /Contents 9 0 R >>".to_string(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
            stream("BT /F 23 Tf 35 245 Td (First page) Tj ET"),
            stream("1 0 0 rg 0 0 300 400 re f"),
            stream("BT /J 26 Tf 40 210 Td <65E5672C8A9E> Tj ET"),
            "<< /Type /Font /Subtype /Type0 /BaseFont /HeiseiKakuGo-W5 /Encoding /UniJIS-UTF16-H /DescendantFonts [11 0 R] >>".to_string(),
            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /HeiseiKakuGo-W5 /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 6 >> >>".to_string(),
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
    fn malformed_frames_and_excessive_lengths_are_rejected_before_allocating() {
        assert_eq!(
            receive::<usize>(&mut u32::MAX.to_le_bytes().as_slice()),
            Err(Failure::TooLarge)
        );
        assert_eq!(
            receive::<usize>(&mut [32, 0, 0, 0].as_slice()),
            Err(Failure::Stopped)
        );
    }

    #[test]
    #[ignore = "requires the pinned native PDFium build"]
    fn renders_text_graphics_and_japanese_in_a_synthetic_pdf() -> Result<(), Failure> {
        let lib = std::env::var_os("SCRINIUM_TEST_PDFIUM").ok_or(Failure::Engine)?;
        let engine = Pdfium::new(Pdfium::bind_to_library(lib).map_err(|_| Failure::Engine)?);
        let document = engine.load_pdf_from_byte_vec(synthetic_pdf(), None)?;
        assert_eq!(document.pages().len(), 3);
        for (index, expected) in ["First page", "", "\u{65e5}\u{672c}\u{8a9e}"]
            .iter()
            .enumerate()
        {
            let (reply, pixels) = process(&document, Request::Page { index, width: 600 })?;
            let Reply::Image {
                width,
                height,
                text,
            } = reply
            else {
                return Err(Failure::Damaged);
            };
            assert_eq!((width, height), (600, 800));
            assert_eq!(text, *expected);
            if index == 1 {
                assert_eq!(&pixels[0..4], &[0, 0, 255, 255]);
            } else {
                assert!(pixels.contains(&0));
            }
        }
        let (reply, _) = process(
            &document,
            Request::Find {
                term: "FIRST".into(),
                start: 1,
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
}
