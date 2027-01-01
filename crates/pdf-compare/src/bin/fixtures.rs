//! Generate the six synthetic PDF comparison cases and independent first-page oracles.
#[path = "fixtures/cases.rs"]
mod cases;
#[path = "fixtures/pdf.rs"]
mod pdf;
#[path = "fixtures/raster.rs"]
mod raster;

use pdf_compare::Result;
use std::{env, fs, path::Path};
use ttf_parser::{Face, GlyphId};

fn main() -> Result<()> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let [directory] = args.as_slice() else {
        return Err("usage: fixtures OUTPUT_DIR".into());
    };
    let latin = env::var_os("SCRINIUM_LATIN_FONT")
        .unwrap_or_else(|| "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf".into());
    let japanese = env::var_os("SCRINIUM_JA_FONT").ok_or("set SCRINIUM_JA_FONT")?;
    generate(
        Path::new(directory),
        &fs::read(latin)?,
        &fs::read(japanese)?,
    )
}

fn generate(directory: &Path, latin: &[u8], japanese: &[u8]) -> Result<()> {
    fs::create_dir_all(directory)?;
    for case in cases::all() {
        let expected = case.oracle()?;
        let font = match case.artwork {
            cases::Artwork::Japanese => japanese,
            _ => latin,
        };
        let doc = pdf::render(&case, font).map_err(|err| format!("{}: {err}", case.name))?;
        let path = directory.join(case.name);
        fs::write(path.with_extension("pdf"), doc)?;
        fs::write(path.with_extension("txt"), expected)?;
        fs::write(path.with_extension("json"), query_file(case.queries)?)?;
    }
    Ok(())
}

// Keep the historical ASCII JSON sidecars byte-for-byte, including spaces
// between search terms and lower-case UTF-16 escapes.
fn query_file(queries: &[&str]) -> Result<String> {
    use std::fmt::Write;

    let mut json = String::from("{\"queries\": [");
    for (index, query) in queries.iter().enumerate() {
        if index != 0 {
            json.push_str(", ");
        }
        for unit in serde_json::to_string(query)?.encode_utf16() {
            if unit < 127 {
                json.push(char::from(unit as u8));
            } else {
                write!(json, "\\u{unit:04x}")?;
            }
        }
    }
    json.push_str("]}\n");
    Ok(json)
}

/// Reject a missing glyph instead of emitting a replacement square into a probe.
fn metrics(face: &Face, ch: char) -> Result<(GlyphId, f32)> {
    let glyph = face
        .glyph_index(ch)
        .ok_or_else(|| format!("missing glyph U+{:04X}", u32::from(ch)))?;
    let width = face.glyph_hor_advance(glyph).ok_or("missing glyph width")?;
    Ok((glyph, f32::from(width)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_first_page_matches_the_reference_corpus() -> Result<()> {
        // CRC32 of the original transcripts and JSON query files, including
        // whitespace and the final newline. Do not derive these from a reader.
        let reference = [
            ("english", 12, 4255429599, 3929905506, 3),
            ("japanese", 1, 1067133875, 1704813076, 4),
            ("formula", 1, 665028887, 542203424, 5),
            ("columns", 1, 2399608986, 453671123, 4),
            ("vector", 1, 1309522111, 3702483251, 3),
            ("scan", 1, 0, 2830546125, 0),
        ];
        let fixtures = cases::all();
        assert_eq!(fixtures.len(), reference.len());
        for (case, (name, count, transcript, queries, terms)) in fixtures.iter().zip(reference) {
            assert_eq!(case.name, name);
            assert_eq!(case.pages.len(), count);
            let expected = case.oracle()?;
            let mut crc = flate2::Crc::new();
            crc.update(expected.as_bytes());
            assert_eq!(crc.sum(), transcript, "{name}");
            crc.reset();
            crc.update(query_file(case.queries)?.as_bytes());
            assert_eq!(crc.sum(), queries, "{name}");
            assert_eq!(case.queries.len(), terms);
            for term in case.queries {
                assert_eq!(expected.matches(term).count(), 1, "{name}: {term}");
            }
        }
        Ok(())
    }

    #[test]
    fn oracle_rejects_queries_outside_page_one_or_with_multiple_hits() {
        let mut case = cases::english();
        case.queries = &["Station 037"];
        assert!(case.oracle().is_err());
        case.queries = &["Station"];
        assert!(case.oracle().is_err());
    }

    #[test]
    fn station_numbers_continue_across_the_twelve_pages() {
        let document = cases::english();
        for (page, lines) in document.pages.iter().enumerate() {
            assert_eq!(lines.len(), 38);
            for (row, line) in lines[1..37].iter().enumerate() {
                let site = page * 36 + row + 1;
                assert!(
                    line.runs[0]
                        .text
                        .starts_with(&format!("Station {site:03}:"))
                );
            }
            assert!(
                lines[37].runs[0]
                    .text
                    .ends_with(&format!("Page {} of 12", page + 1))
            );
        }
    }

    #[test]
    fn query_metadata_is_ascii_and_round_trips_escaped_terms() -> Result<()> {
        let terms = ["quoted \"term\"", "\u{1f30d}", "line\nbreak"];
        let file = query_file(&terms)?;
        assert!(file.is_ascii());
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&file)?["queries"],
            serde_json::json!(terms)
        );
        Ok(())
    }

    #[test]
    fn distinct_columns_and_formula_baselines() {
        let columns = cases::columns();
        let lines = &columns.pages[0];
        assert_eq!((lines[1].x, lines[1].y), (40, 694));
        assert_eq!((lines[42].x, lines[42].y), (316, 694));
        assert_eq!(lines[41].y, 77);
        let formula = cases::formula();
        let runs = &formula.pages[0][3].runs;
        assert_eq!(
            runs.iter().map(|r| (r.size, r.rise)).collect::<Vec<_>>(),
            [(14, 0), (9, -4), (14, 0), (9, 6), (14, 0)]
        );
        assert!(cases::scan().pages[0].is_empty());
    }
}
