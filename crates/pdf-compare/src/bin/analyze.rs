//! Analyze first-page text, positions and RGB output against PDFium and Poppler.
#[path = "analyze/alignment.rs"]
mod alignment;

use pdf_compare::{
    Result,
    analysis::{Fixture, Glyph, cell, corpus, read_positions, text_metrics, visible},
};
use std::{
    collections::HashMap,
    env, fs,
    io::{self, Write},
    path::Path,
    process::Command,
};

struct BoxMetrics {
    missing: usize,
    compared: usize,
    mean: Option<f64>,
    max: Option<f64>,
}

fn center(&(_, left, top, right, bottom): &Glyph) -> (f64, f64) {
    (f64::midpoint(left, right), f64::midpoint(top, bottom))
}

fn box_metrics(expected: &str, boxes: &[Glyph], reference: &[Glyph]) -> BoxMetrics {
    // Count expected occurrences, independently of which positions can be aligned.
    let mut needed: HashMap<char, usize> = HashMap::new();
    for c in visible(expected) {
        *needed.entry(c).or_default() += 1;
    }
    for glyph in boxes {
        if let Some(n) = needed.get_mut(&glyph.0) {
            *n = n.saturating_sub(1);
        }
    }
    let pairs = alignment::pairs(boxes, reference);
    let compared = pairs.len();
    let mut sum = 0.;
    let mut correction = 0.;
    let mut max: f64 = 0.;
    for (i, j) in pairs {
        let (x, y) = center(&boxes[i]);
        let (rx, ry) = center(&reference[j]);
        let distance = (x - rx).hypot(y - ry);
        max = max.max(distance);
        // Compensated addition limits drift when short and long offsets coexist.
        let adjusted = distance - correction;
        let next = sum + adjusted;
        correction = (next - sum) - adjusted;
        sum = next;
    }
    BoxMetrics {
        missing: needed.values().sum(),
        compared,
        mean: (compared != 0).then(|| sum / compared as f64),
        max: (compared != 0).then_some(max),
    }
}

fn raster_metrics(reference: &[u8], frames: [&[u8]; 2]) -> Result<(usize, [Option<f64>; 2])> {
    if !reference.len().is_multiple_of(3) || frames.iter().any(|f| f.len() != reference.len()) {
        return Err("Unexpected frame length".into());
    }
    let mut pixels = 0;
    let mut sums = [0u64; 2];
    let [a, b] = frames.map(|image| image.as_chunks::<3>().0);
    for ((target, first), second) in reference.as_chunks::<3>().0.iter().zip(a).zip(b) {
        // Include both spurious and missing ink using one common mask.
        if target
            .iter()
            .chain(first)
            .chain(second)
            .any(|&value| value < 245)
        {
            pixels += 1;
            for (sum, image) in sums.iter_mut().zip([first, second]) {
                for (v, r) in image.iter().zip(target) {
                    *sum += u64::from(v.abs_diff(*r));
                }
            }
        }
    }
    Ok((
        pixels,
        sums.map(|total| (pixels != 0).then(|| total as f64 / (3 * pixels) as f64)),
    ))
}

fn ppm(bytes: &[u8], width: usize, height: usize) -> Result<&[u8]> {
    let header = format!("P6\n{width} {height}\n255\n");
    let rgb = bytes
        .strip_prefix(header.as_bytes())
        .ok_or("Unexpected Poppler header")?;
    let expected = width.checked_mul(height).and_then(|n| n.checked_mul(3));
    if Some(rgb.len()) != expected {
        return Err("Unexpected Poppler frame length".into());
    }
    Ok(rgb)
}

fn poppler(pdf: &Path, width: usize, height: usize) -> Result<Vec<u8>> {
    let result = Command::new("pdftoppm")
        .args(["-singlefile", "-cropbox", "-scale-to-x"])
        .arg(width.to_string())
        .arg("-scale-to-y")
        .arg(height.to_string())
        .arg(pdf.canonicalize()?)
        .output()?;
    if !result.status.success() {
        return Err(format!(
            "Poppler failed for {}: {}",
            pdf.display(),
            String::from_utf8_lossy(&result.stderr)
        )
        .into());
    }
    Ok(result.stdout)
}

fn rounded(value: Option<f64>) -> Result<String> {
    let Some(value) = value else {
        return Ok(String::new());
    };
    if !value.is_finite() {
        return Err("Non-finite metric".into());
    }
    // Retain the original CSV convention for integral floats, e.g. 0.0.
    let number: f64 = format!("{value:.4}").parse()?;
    Ok(format!("{number:?}"))
}

fn rows(out: &mut Vec<u8>, case: &Fixture, results: &Path, width: usize) -> Result<()> {
    let engines = ["pdfium", "hayro"];
    let [pdfium, hayro] = engines.map(|engine| case.output(results, width, engine));
    let frames = [
        fs::read(pdfium.join("page.rgb"))?,
        fs::read(hayro.join("page.rgb"))?,
    ];
    let row = width
        .checked_mul(3)
        .filter(|&size| size > 0)
        .ok_or("Invalid page width")?;
    if frames[0].is_empty()
        || !frames[0].len().is_multiple_of(row)
        || frames[0].len() != frames[1].len()
    {
        return Err(format!("Unexpected RGB size for {}", case.name).into());
    }
    let height = frames[0].len() / row;
    let reference = poppler(&case.pdf, width, height)?;
    let (pixels, errors) =
        raster_metrics(ppm(&reference, width, height)?, [&frames[0], &frames[1]])?;
    let positions = [read_positions(&pdfium)?, read_positions(&hayro)?];
    for (i, folder) in [pdfium, hayro].iter().enumerate() {
        let raw = fs::read_to_string(folder.join("text.txt"))?;
        let text = text_metrics(&case.expected, &raw, &case.queries);
        let glyphs = box_metrics(&case.expected, &positions[i], &positions[0]);
        let boolean = |value| if value { "True" } else { "False" };
        write!(
            out,
            "{width},{},{},{},{},{},{},{},{},",
            cell(&case.name),
            engines[i],
            text.nonspace,
            boolean(text.chars_match),
            boolean(text.text_match),
            text.lines,
            text.queries,
            text.hits
        )?;
        writeln!(
            out,
            "{},{},{},{},{},{pixels},{}",
            positions[i].len(),
            glyphs.missing,
            glyphs.compared,
            rounded(glyphs.mean)?,
            rounded(glyphs.max)?,
            rounded(errors[i])?
        )?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [folder, results, width] = args.as_slice() else {
        return Err("Usage: analyze CORPUS OUTPUTS WIDTH".into());
    };
    let width = width.to_str().ok_or("Invalid width")?.parse()?;
    let mut out = concat!(
        "width,case,engine,nonspace_chars,chars_match,text_match,lines,queries,hits,",
        "boxes,missing_boxes,compared_boxes,mean_center_px,max_center_px,foreground_pixels,mae\n"
    )
    .as_bytes()
    .to_vec();
    for case in corpus(Path::new(folder))? {
        rows(&mut out, &case, Path::new(results), width)?;
    }
    io::stdout().lock().write_all(&out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(c: char, x: f64) -> Glyph {
        (c, x, 0., x + 1., 1.)
    }

    #[test]
    fn realign_after_a_missing_box() {
        let baseline = [('a', 0., 0., 2., 2.), ('b', 1., 2., 5., 4.)];
        let moved = [('b', 5., 6., 7., 8.)];
        let result = box_metrics("a b", &moved, &baseline);
        assert_eq!((result.missing, result.compared), (1, 1));
        assert_eq!(result.mean, Some(5.));
        assert_eq!(result.max, Some(5.));
    }

    #[test]
    fn repeated_characters_are_never_filtered_and_ties_use_the_earliest_match() {
        let baseline = vec![at('a', 0.); 250];
        let mut shifted = vec![at('b', 1.)];
        shifted.extend(&baseline);
        let result = box_metrics("aa", &shifted, &baseline);
        assert_eq!(result.compared, 250);
        assert_eq!(result.mean, Some(0.));
        let original = [at('a', 3.), at('b', 22.), at('a', 6.)];
        assert_eq!(box_metrics("a", &[at('a', 1.)], &original).mean, Some(2.));
        let swapped = [at('b', 21.), at('a', 12.)];
        assert_eq!(box_metrics("ba", &swapped, &original[..2]).mean, Some(1.));
    }

    #[test]
    fn scan_has_no_positions_or_distances() {
        let result = box_metrics("", &[], &[]);
        assert_eq!(result.missing, 0);
        assert_eq!((result.mean, result.max), (None, None));
        assert_eq!(
            box_metrics("a a b", &[at('a', 1.), at('c', 2.)], &[]).missing,
            2
        );
    }

    #[test]
    fn common_foreground_includes_faint_color_and_omissions() -> Result<()> {
        let reference = [255, 255, 255, 0, 0, 0, 245, 255, 255];
        let frame = [255, 244, 255, 255, 255, 255, 255, 255, 255];
        let (pixels, errors) = raster_metrics(&reference, [&frame, &reference])?;
        assert_eq!(pixels, 2);
        assert_eq!(errors, [Some((11. + 255. * 3.) / 6.), Some(0.)]);
        assert_eq!(
            raster_metrics(&[255; 3], [&[255; 3]; 2])?,
            (0, [None, None])
        );
        Ok(())
    }

    #[test]
    fn reject_incomplete_frames_and_bad_headers() {
        assert!(raster_metrics(&[0; 6], [&[0; 6], &[0; 3]]).is_err());
        assert!(raster_metrics(&[0; 5], [&[0; 5]; 2]).is_err());
        assert!(ppm(b"P6\n1 1\n255\nrgb", 1, 1).is_ok());
        for bad in [
            b"P6\n1 1\n255\nrg".as_slice(),
            b"P6\n1 2\n255\nrgb",
            b"P6\n1 1\n255\nrgbx",
        ] {
            assert!(ppm(bad, 1, 1).is_err());
        }
    }

    #[test]
    fn decimals_match_the_recorded_csv() -> Result<()> {
        assert_eq!(rounded(None)?, "");
        assert_eq!(rounded(Some(0.))?, "0.0");
        assert_eq!(rounded(Some(1.23456))?, "1.2346");
        assert_eq!(rounded(Some(1.03125))?, "1.0312");
        Ok(())
    }
}
