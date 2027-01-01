//! Parse the common corpus and compare its text without losing separators.
use crate::Result;
use std::{
    fs,
    path::{Path, PathBuf},
};
use unicase::UniCase;

/// One code point and its left, top, right and bottom coordinates in pixels.
pub type Glyph = (char, f64, f64, f64, f64);

/// The expected page and the queries used for both engines and both widths.
pub struct Fixture {
    /// Original PDF passed to Poppler.
    pub pdf: PathBuf,
    /// Unescaped stem as used in the probe output directory.
    pub name: String,
    /// Reference text from the fixture or from Poppler.
    pub expected: String,
    /// Search terms, including repetitions.
    pub queries: Vec<String>,
}

/// Read the same cases in filename order for every report.
pub fn corpus(folder: &Path) -> Result<Vec<Fixture>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "pdf") {
            paths.push(path);
        }
    }
    paths.sort();
    if paths.is_empty() {
        return Err("No PDF fixtures found".into());
    }
    paths.into_iter().map(Fixture::read).collect()
}

impl Fixture {
    fn read(pdf: PathBuf) -> Result<Self> {
        let name = pdf
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or("Invalid PDF name")?
            .to_owned();
        let expected = fs::read_to_string(pdf.with_extension("txt"))?;
        let queries = queries(&fs::read(pdf.with_extension("json"))?)?;
        Ok(Self {
            pdf,
            name,
            expected,
            queries,
        })
    }

    /// Locate previously recorded observations without rerunning the probe.
    pub fn output(&self, results: &Path, width: usize, engine: &str) -> PathBuf {
        results
            .join(width.to_string())
            .join(&self.name)
            .join(engine)
    }
}

fn queries(bytes: &[u8]) -> Result<Vec<String>> {
    let mut metadata: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(bytes)?;
    Ok(serde_json::from_value(
        metadata.remove("queries").ok_or("Missing queries")?,
    )?)
}

/// Read positions only after validating the tuple shape and coordinate ranges.
pub fn read_positions(folder: &Path) -> Result<Vec<Glyph>> {
    positions(&fs::read(folder.join("positions.json"))?)
}

fn positions(bytes: &[u8]) -> Result<Vec<Glyph>> {
    let glyphs: Vec<Glyph> = serde_json::from_slice(bytes)?;
    for &(_, left, top, right, bottom) in &glyphs {
        if ![left, top, right, bottom].into_iter().all(f64::is_finite)
            || left < 0.
            || top < 0.
            || left >= right
            || top >= bottom
        {
            return Err("Invalid glyph bounds".into());
        }
    }
    Ok(glyphs)
}

/// Return a valid CSV field for a fixture name.
pub fn cell(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

/// Include the ASCII information separators recognized by the original reader.
pub fn whitespace(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}

/// Discard leading, trailing and repeated whitespace when splitting search text.
pub fn words(s: &str) -> impl Iterator<Item = &str> {
    s.split(whitespace).filter(|word| !word.is_empty())
}

/// Iterate non-whitespace Unicode scalar values in reading order.
pub fn visible(s: &str) -> impl Iterator<Item = char> {
    s.chars().filter(|&c| !whitespace(c))
}

/// Independent measures of copy fidelity and normalized substring search.
pub struct TextMetrics {
    /// Number of non-whitespace code points in the probe output.
    pub nonspace: usize,
    /// Copy accuracy with whitespace removed.
    pub chars_match: bool,
    /// Copy accuracy with each separator sequence reduced to one space.
    pub text_match: bool,
    /// Number of lines, excluding the empty suffix after a final separator.
    pub lines: usize,
    /// Count of queries in the original fixture.
    pub queries: usize,
    /// Count of matching queries after Unicode case folding.
    pub hits: usize,
}

/// Preserve case for copy comparisons and fold it only for search.
pub fn text_metrics(expected: &str, raw: &str, queries: &[String]) -> TextMetrics {
    let normalize = |s: &str| UniCase::new(words(s).collect::<Vec<_>>().join(" ")).to_folded_case();
    let text = normalize(raw);
    let lines = raw
        .replace("\r\n", "\n")
        .split_terminator([
            '\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
            '\u{2029}',
        ])
        .count();
    TextMetrics {
        nonspace: visible(raw).count(),
        chars_match: visible(raw).eq(visible(expected)),
        text_match: words(raw).eq(words(expected)),
        lines,
        queries: queries.len(),
        hits: queries
            .iter()
            .filter(|q| text.contains(&normalize(q)))
            .count(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_breaks_matter_for_search_and_copy() {
        let result = text_metrics(
            "One two\nThree",
            "One  \t twoThree",
            &["oNE two".into(), "two Three".into()],
        );
        assert_eq!((result.hits, result.queries, result.lines), (1, 2, 1));
        assert!(result.chars_match);
        assert!(!result.text_match);
        assert_eq!(result.nonspace, 11);
    }

    #[test]
    fn full_case_folding_preserves_word_and_line_boundaries() {
        let text = "Stra\u{df}e\u{a0}IS\r\n\u{fb00}\u{1c}\u{672c}\u{2028}end\u{85}";
        let result = text_metrics(text, text, &["STRASSE is ff".into(), "ff\u{672c}".into()]);
        assert_eq!((result.hits, result.queries, result.lines), (1, 2, 4));
        assert!(result.text_match && result.chars_match);
        assert_eq!(text_metrics("", "", &[]).lines, 0);
    }

    #[test]
    fn csv_retains_commas_quotes_and_newlines_as_one_cell() {
        assert_eq!(cell("a,\"b\nc"), "\"a,\"\"b\nc\"");
        assert_eq!(cell("A"), "A");
    }

    #[test]
    fn required_query_array_must_contain_only_strings() -> Result<()> {
        for invalid in ["[]", "{}", r#"{"queries":1}"#, r#"{"queries":[null]}"#] {
            assert!(queries(invalid.as_bytes()).is_err());
        }
        assert_eq!(queries(br#"{"queries":["a","a"]}"#)?, ["a", "a"]);
        Ok(())
    }

    #[test]
    fn reject_invalid_coordinates_and_multicharacter_boxes() {
        for invalid in [
            r#"[["ab",1,2,3,4]]"#,
            r#"[["a",1,2,0,4]]"#,
            r#"[["a",1,2,3]]"#,
            r#"[["a",1,2,3,1e999]]"#,
        ] {
            assert!(positions(invalid.as_bytes()).is_err());
        }
    }
}
