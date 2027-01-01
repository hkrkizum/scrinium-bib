//! Inspect real preview text, selection geometry and search at two zoom levels.
use super::{
    Path, Result, fs,
    manuscripts::{frame, reply, worker},
};
use crate::environment::Profile;
use serde_json::{Value, json};

fn total(count: usize, hits: usize) -> Result {
    if !matches!((count, hits), (6, 19) | (8, 28)) {
        return Err(format!(
            "Expected 19 synthetic or 28 extended queries, got {hits} in {count} cases"
        )
        .into());
    }
    Ok(())
}

fn lines(s: &str) -> Vec<Vec<&str>> {
    // A form feed marks a column boundary. Splitting it as ordinary
    // whitespace would hide a line change and merge adjacent columns.
    let whitespace = |c: char| c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}');
    s.trim_matches(whitespace)
        .lines()
        .flat_map(|line| {
            line.split([
                '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
                '\u{2029}',
            ])
        })
        .map(|line| line.split(whitespace).filter(|s| !s.is_empty()).collect())
        .collect()
}

fn number(value: &Value) -> Result<usize> {
    Ok(value
        .as_u64()
        .ok_or("Invalid pixel coordinate")?
        .try_into()?)
}

fn verify(mut stream: &[u8], expected: &str, count: usize) -> Result<String> {
    if number(&reply(&mut stream)?["Ready"])? == 0 {
        return Err("Failed to open PDF".into());
    }
    let page = reply(&mut stream)?;
    let image = &page["Image"];
    let w = number(&image["width"])?;
    let h = number(&image["height"])?;
    let length = w
        .checked_mul(h)
        .and_then(|n| n.checked_mul(4))
        .ok_or("Invalid preview size")?;
    let (raster, tail) = stream
        .split_at_checked(length)
        .ok_or("Incomplete preview")?;
    stream = tail;
    if !raster.iter().any(|&p| p < 245) {
        return Err("Missing page ink".into());
    }
    let text = image["text"].as_str().ok_or("Missing text")?;
    let observed = lines(text);
    let target = lines(expected);
    if observed != target {
        return Err(format!(
            "Changed text or line breaks: expected {} lines, observed {}",
            target.len(),
            observed.len()
        )
        .into());
    }
    // A zoomed preview may use smaller pixels than the selection layer.
    let (gw, gh) = if let Some(size) = image.get("glyph_size") {
        let [width, height] = size.as_array().ok_or("Invalid selection size")?.as_slice() else {
            return Err("Missing selection size".into());
        };
        (number(width)?, number(height)?)
    } else {
        (w, h)
    };
    let mut copied = String::new();
    for item in image["glyphs"].as_array().ok_or("Missing glyphs")? {
        let [glyph, rect] = item.as_array().ok_or("Missing glyph pair")?.as_slice() else {
            return Err("Incomplete glyph".into());
        };
        let value = glyph.as_str().ok_or("Missing glyph text")?;
        copied.push_str(value);
        let [l, t, r, b] = rect
            .as_array()
            .ok_or("Missing glyph coordinates")?
            .as_slice()
        else {
            return Err("Incomplete glyph bounds".into());
        };
        let (left, top, right, bottom) = (number(l)?, number(t)?, number(r)?, number(b)?);
        if !value.trim().is_empty() && (left >= right || right > gw || top >= bottom || bottom > gh)
        {
            return Err("Invalid selection bounds".into());
        }
    }
    if copied != text {
        return Err("Copied text differs from displayed text".into());
    }
    for i in 1..=count {
        if reply(&mut stream)? != json!({"Found":0}) {
            return Err(format!("Missed query {i}").into());
        }
    }
    Ok(format!(
        "preview={w}x{h} selection={gw}x{gh} lines={} queries={count}",
        observed.len()
    ))
}

fn page(profile: &Profile, gui: &Path, path: &Path, width: usize) -> Result<usize> {
    let data = fs::read(path)?;
    let text = fs::read_to_string(path.with_extension("txt"))?;
    let metadata: Value = serde_json::from_slice(&fs::read(path.with_extension("json"))?)?;
    let queries = metadata["queries"].as_array().ok_or("Missing queries")?;
    let mut request = vec![];
    frame(&mut request, &json!(data.len()))?;
    request.extend(data);
    frame(&mut request, &json!({"Page":{"index":0,"width":width}}))?;
    for term in queries {
        let query = term.as_str().ok_or("Missing query")?;
        frame(&mut request, &json!({"Find":{"term":query,"start":0}}))?;
    }
    let stream = worker(profile, gui, &["--pdf-render-worker"], &request, 90, true)?;
    let result = verify(&stream, &text, queries.len())?;
    println!("{} at {width} {result}", path.display());
    Ok(queries.len())
}

pub(super) fn run(gui: &Path, corpus: &Path) -> Result {
    let profile = Profile::new()?;
    let mut cases = vec![
        "columns", "english", "formula", "japanese", "scan", "vector",
    ];
    if corpus.join("joss.pdf").exists() || corpus.join("stat.pdf").exists() {
        cases.extend(["joss", "stat"])
    }
    let mut failures = vec![];
    for width in [1200, 2400] {
        let mut hits = 0;
        let start = failures.len();
        for name in &cases {
            match page(&profile, gui, &corpus.join(format!("{name}.pdf")), width) {
                Ok(n) => hits += n,
                Err(e) => failures.push(format!("{name} at {width}: {e}")),
            }
        }
        if start == failures.len() {
            total(cases.len(), hits)?;
            println!(
                "Passed {} pages and {hits} queries at width {width}",
                cases.len()
            );
        }
    }
    if !failures.is_empty() {
        return Err(failures.join("; ").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_feed_breaks_columns_like_the_original_reader() {
        for mark in [
            "\u{c}", "\r\n", "\r", "\u{b}", "\u{1c}", "\u{1d}", "\u{1e}", "\u{85}", "\u{2028}",
            "\u{2029}",
        ] {
            assert_eq!(lines(&format!("first{mark}second")), lines("first\nsecond"));
        }
        assert_eq!(
            lines("first\u{c}second\nthird"),
            lines("first\nsecond\nthird")
        );
        assert_ne!(lines("title   \u{c}text"), lines("title text"));
        assert!(lines("\n\t ").is_empty());
    }

    #[test]
    fn line_breaks_survive_spacing_and_selection_uses_its_own_scale() -> Result {
        let trial = |text: &str, right: u32, found: usize, ink: u8| -> Result<Vec<u8>> {
            let mut stream = vec![];
            frame(&mut stream, &json!({"Ready":1}))?;
            let glyphs = json!([
                ["a", [0, 0, right, 2]],
                ["\n", [0, 0, 0, 0]],
                ["b", [1, 2, 4, 4]]
            ]);
            frame(
                &mut stream,
                &json!({"Image":{"width":2,"height":2,"glyph_size":[4,4],"glyphs":glyphs,"text":text}}),
            )?;
            stream.extend([ink; 16]);
            frame(&mut stream, &json!({"Found":found}))?;
            Ok(stream)
        };
        let valid = trial("a\nb", 4, 0, 150)?;
        verify(&valid, " a \n  b \n", 1)?;
        assert!(verify(&valid, "a b", 1).is_err());
        assert!(verify(&valid, "a\nb", 2).is_err());
        for bad in [
            trial("a\nb", 5, 0, 150)?,
            trial("a\nb", 4, 1, 150)?,
            trial("a\nb", 4, 0, 255)?,
            trial("a\n b", 4, 0, 150)?,
        ] {
            assert!(verify(&bad, "a\nb", 1).is_err());
        }
        Ok(())
    }

    #[test]
    fn synthetic_and_extended_corpora_have_fixed_query_counts() {
        for (count, queries) in [(6, 19), (8, 28)] {
            assert!(total(count, queries).is_ok());
            assert!(total(count, queries - 1).is_err());
        }
        assert!(total(7, 28).is_err())
    }
}
