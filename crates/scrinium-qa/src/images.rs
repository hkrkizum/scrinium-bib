//! Fully decode one static documentation image at a time, with bounded input and output.
use crate::error::Result;
use image::{
    ImageDecoder, ImageFormat, Limits,
    codecs::{jpeg::JpegDecoder, png::PngDecoder, webp::WebPDecoder},
};
use std::{
    fs::{self, File},
    io::{Cursor, Read},
    path::Path,
};

const MAX_FILE: u64 = 16 * 1024 * 1024;
const MAX_SIDE: u32 = 8192;
const MAX_DECODED: u64 = 64 * 1024 * 1024;

fn pixels(mut decoder: impl ImageDecoder, mut limits: Limits) -> Result<()> {
    let (width, height) = decoder.dimensions();
    limits.check_dimensions(width, height)?;
    let size = decoder.total_bytes();
    if size == 0 {
        return Err("Empty image".into());
    }
    limits.reserve(size)?;
    decoder.set_limits(limits)?;
    let mut buffer = vec![0; size.try_into()?];
    decoder.read_image(&mut buffer)?;
    Ok(())
}

fn decode(bytes: &[u8], format: ImageFormat) -> Result<()> {
    if image::guess_format(bytes)? != format {
        return Err("Image format does not match the extension".into());
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_DECODED);
    let input = Cursor::new(bytes);
    match format {
        ImageFormat::Png => {
            let decoder = PngDecoder::with_limits(input, limits.clone())?;
            if decoder.is_apng()? {
                return Err("Expected a static PNG".into());
            }
            pixels(decoder, limits)
        }
        ImageFormat::Jpeg => pixels(JpegDecoder::new(input)?, limits),
        ImageFormat::WebP => {
            let decoder = WebPDecoder::new(input)?;
            if decoder.has_animation() {
                return Err("Expected a static WebP".into());
            }
            pixels(decoder, limits)
        }
        _ => Err("Unsupported documentation image".into()),
    }
}

fn check_file(root: &Path, path: &Path) -> Result<()> {
    let file = root.join(path);
    if !file.starts_with(root) || file.canonicalize()? != file || !fs::metadata(&file)?.is_file() {
        return Err("Expected a regular file in the repository".into());
    }
    let mut bytes = Vec::new();
    File::open(&file)?
        .take(MAX_FILE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err("Image exceeds the encoded byte limit".into());
    }
    decode(&bytes, ImageFormat::from_path(path)?)
}

/// Check the local image paths selected by the documentation policy in one process.
pub fn check(paths: &[String]) -> Result<()> {
    let root = std::env::current_dir()?.canonicalize()?;
    for path in paths {
        check_file(&root, Path::new(path))
            .map_err(|e| format!("Invalid documentation image {path}: {e}"))?;
    }
    println!("Documentation images: {} decoded.", paths.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::RgbImage;

    #[test]
    fn reject_excessive_dimensions_and_file_sizes() -> Result<()> {
        let mut out = Cursor::new(Vec::new());
        RgbImage::new(MAX_SIDE + 1, 1).write_to(&mut out, ImageFormat::Png)?;
        assert!(decode(out.get_ref(), ImageFormat::Png).is_err());
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let path = Path::new("example.jpg");
        fs::write(root.join(path), sample(ImageFormat::Jpeg)?)?;
        check_file(&root, path)?;
        File::options()
            .write(true)
            .open(root.join(path))?
            .set_len(MAX_FILE + 1)?;
        assert!(check_file(&root, path).is_err());
        Ok(())
    }

    fn sample(format: ImageFormat) -> Result<Vec<u8>> {
        let mut out = Cursor::new(Vec::new());
        RgbImage::new(8, 8).write_to(&mut out, format)?;
        Ok(out.into_inner())
    }

    #[test]
    fn decodes_each_static_format_only_under_its_own_extension() -> Result<()> {
        for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP] {
            let bytes = sample(format)?;
            decode(&bytes, format)?;
            let other = if format == ImageFormat::Png {
                ImageFormat::Jpeg
            } else {
                ImageFormat::Png
            };
            assert!(decode(&bytes, other).is_err());
        }
        Ok(())
    }

    #[test]
    fn intact_signature_dimensions_and_trailer_do_not_prove_valid_pixels() -> Result<()> {
        let mut png = sample(ImageFormat::Png)?;
        let start = png
            .windows(4)
            .position(|p| p == b"IDAT")
            .ok_or("No PNG payload")?
            + 4;
        png[start] = 0;
        assert!(png.ends_with(b"\0\0\0\0IEND\xaeB\x60\x82"));
        assert!(decode(&png, ImageFormat::Png).is_err());
        Ok(())
    }

    #[test]
    fn rejects_broken_jpeg_and_webp_with_expected_markers() -> Result<()> {
        let mut jpeg = sample(ImageFormat::Jpeg)?;
        let scan = jpeg
            .windows(2)
            .position(|p| p == [0xff, 0xda])
            .ok_or("Missing scan")?;
        jpeg[scan + 2..scan + 4].fill(0);
        assert!(jpeg.ends_with(&[0xff, 0xd9]));
        assert!(decode(&jpeg, ImageFormat::Jpeg).is_err());
        let mut webp = sample(ImageFormat::WebP)?;
        webp[20..].fill(0);
        assert_eq!(&webp[8..12], b"WEBP");
        assert!(decode(&webp, ImageFormat::WebP).is_err());
        Ok(())
    }
}
