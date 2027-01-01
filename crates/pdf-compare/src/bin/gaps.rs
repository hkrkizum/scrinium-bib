//! Infer spacing only from previously recorded Hayro glyphs.
use pdf_compare::{
    Result,
    analysis::{
        Fixture, Glyph, cell, corpus, read_positions, text_metrics, visible, whitespace, words,
    },
};
use std::{
    collections::BTreeSet,
    env, fs,
    io::{self, Write},
    path::Path,
};

fn boundaries(text: &str) -> BTreeSet<usize> {
    let mut positions = BTreeSet::new();
    let mut offset = 0;
    for word in words(text) {
        if offset != 0 {
            positions.insert(offset);
        }
        offset += word.chars().count();
    }
    positions
}

fn infer(text: &str, boxes: &[Glyph], ratio: f64) -> Result<String> {
    if !visible(text).eq(boxes.iter().map(|b| b.0)) {
        return Err("Cannot pair text and boxes".into());
    }
    if boxes.is_empty() {
        return Ok(text.to_owned());
    }
    let mut heights: Vec<_> = boxes
        .iter()
        .map(|&(_, _, top, _, bottom)| bottom - top)
        .collect();
    heights.sort_unstable_by(f64::total_cmp);
    let n = heights.len();
    let height = f64::midpoint(heights[(n - 1) / 2], heights[n / 2]);

    let mut result = String::new();
    let mut glyphs = boxes.iter();
    let mut previous: Option<&Glyph> = None;
    for c in text.chars() {
        if whitespace(c) {
            previous = None;
        } else {
            let current = glyphs.next().ok_or("Missing glyph")?;
            let (_, left, top, _, _) = *current;
            if let Some(&(prior, x, y, right, _)) = previous {
                if left < x - height && (top - y).abs() > height * 0.65 {
                    result.push('\n');
                } else if c.is_ascii_alphanumeric()
                    && prior.is_ascii_alphanumeric()
                    && left - right > height * ratio
                {
                    result.push(' ');
                }
            }
            previous = Some(current);
        }
        result.push(c);
    }
    Ok(result)
}

fn rows(out: &mut Vec<u8>, case: &Fixture, results: &Path, width: usize) -> Result<()> {
    let folder = case.output(results, width, "hayro");
    let text = fs::read_to_string(folder.join("text.txt"))?;
    let boxes = read_positions(&folder)?;
    let target = boundaries(&case.expected);
    for ratio in [None, Some(0.25), Some(0.35), Some(0.45), Some(0.55)] {
        let candidate = ratio.map(|r| infer(&text, &boxes, r)).transpose()?;
        let raw = candidate.as_deref().unwrap_or(&text);
        let metrics = text_metrics(&case.expected, raw, &case.queries);
        let label = ratio
            .map(|r| r.to_string())
            .unwrap_or_else(|| "raw".to_owned());
        write!(
            out,
            "{width},{},{label},{},{},{},",
            cell(&case.name),
            metrics.hits,
            metrics.queries,
            metrics.lines
        )?;
        if metrics.chars_match {
            let actual = boundaries(raw);
            let correct = actual.intersection(&target).count();
            writeln!(
                out,
                "{correct},{},{}",
                actual.len() - correct,
                target.len() - correct
            )?;
        } else {
            // Character offsets cannot be compared after an insertion or deletion.
            writeln!(out, ",,")?;
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [folder, results] = args.as_slice() else {
        return Err("Usage: gaps CORPUS OUTPUTS".into());
    };
    let cases = corpus(Path::new(folder))?;
    let mut out = b"width,case,ratio,hits,queries,lines,correct,extra,missing\n".to_vec();
    for width in [1200, 2400] {
        for case in &cases {
            rows(&mut out, case, Path::new(results), width)?;
        }
    }
    io::stdout().lock().write_all(&out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gap_and_return_to_left_margin() -> Result<()> {
        let boxes = [
            ('A', 5., 1., 10., 11.),
            ('B', 15., 1., 20., 11.),
            ('C', 0., 21., 5., 31.),
        ];
        assert_eq!(infer("ABC", &boxes, 0.35)?, "A B\nC");
        assert_eq!(infer("A BC", &boxes, 0.55)?, "A B\nC");
        assert_eq!(infer("ABC", &boxes, 0.5)?, "AB\nC");
        Ok(())
    }

    #[test]
    fn repeated_ligature_and_non_latin_text() -> Result<()> {
        let glyph = ('f', 1., 1., 4., 11.);
        let boxes = [glyph, glyph, ('\u{672c}', 11., 1., 19., 11.)];
        assert_eq!(infer("ff\u{672c}", &boxes, 0.35)?, "ff\u{672c}");
        assert_eq!(infer("", &[], 0.35)?, "");
        Ok(())
    }

    #[test]
    fn cannot_align_text_and_boxes() {
        assert!(infer("a", &[], 0.35).is_err());
        assert!(infer("a", &[('b', 0., 0., 1., 1.)], 0.35).is_err());
    }

    #[test]
    fn only_count_boundaries_between_words_in_code_points() {
        assert_eq!(boundaries("  one  two\nthree\n"), BTreeSet::from([3, 6]));
        assert_eq!(boundaries("\u{672c}  y"), BTreeSet::from([1]));
    }
}
