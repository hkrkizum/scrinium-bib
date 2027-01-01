//! Validate actual worker replies independently of the rendering implementation.
use super::{Path, Profile, Result, worker};
use crate::documents::manuscripts::{draft, frame, reply};
use serde_json::{Value, json};
use std::{fmt::Write, io::Read};

fn bytes<'a>(stream: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (head, tail) = stream.split_at_checked(n).ok_or("Truncated frame")?;
    *stream = tail;
    Ok(head)
}

fn integer(stream: &mut &[u8]) -> Result<usize> {
    let mut n = [0; 4];
    stream.read_exact(&mut n)?;
    Ok(u32::from_le_bytes(n) as usize)
}

fn positive(stream: &mut &[u8]) -> Result<f32> {
    let n = f32::from_bits(integer(stream)? as u32);
    if !n.is_finite() || n <= 0. {
        return Err("Invalid point size".into());
    }
    Ok(n)
}

fn raster<'a>(data: &mut &'a [u8], pages: usize) -> Result<(f32, &'a [u8])> {
    if integer(data)? != pages {
        return Err("Unexpected DOCX page count".into());
    }
    let width = integer(data)?;
    let height = integer(data)?;
    let points = positive(data)?;
    if !(1..=3072).contains(&width) || !(1..=3072).contains(&height) {
        return Err("Invalid DOCX page size".into());
    }
    let pixels = bytes(data, width * height * 4)?;
    if !pixels.iter().any(|p| *p < 160) {
        return Err("Blank DOCX page".into());
    }
    Ok((points, pixels))
}

pub(super) fn single(mut data: &[u8]) -> Result {
    let (points, _) = raster(&mut data, 1)?;
    if points <= 500. || points >= 700. || !data.is_empty() {
        return Err("Unexpected page width or trailing bytes".into());
    }
    Ok(())
}

pub(super) fn stream(mut data: &[u8]) -> Result {
    let len = integer(&mut data)?;
    if !(1..=32 * 1024 * 1024).contains(&len) {
        return Err("Unbounded map".into());
    }
    let mut map = bytes(&mut data, len)?;
    if integer(&mut map)? != 2 {
        return Err("Missing page layout".into());
    }
    let mut last = false;
    for _ in 0..integer(&mut map)? {
        let len = integer(&mut map)?;
        if std::str::from_utf8(bytes(&mut map, len)?)? == "Last page" {
            last = true
        }
    }
    if !last {
        return Err("Missing last paragraph".into());
    }
    let mut points = [0.; 2];
    for width in &mut points {
        *width = positive(&mut map)?;
        positive(&mut map)?;
        let count = integer(&mut map)?;
        if count == 0 {
            return Err("Empty page map".into());
        }
        bytes(&mut map, count.checked_mul(28).ok_or("Invalid run count")?)?;
    }
    if !map.is_empty() {
        return Err("Surplus map data".into());
    }
    let mut pages = vec![];
    for index in [0, 1, 1] {
        let (width, pixels) = raster(&mut data, 2)?;
        if (width - points[index]).abs() >= 0.01 {
            return Err("Stale page map".into());
        }
        pages.push(pixels);
    }
    if pages[0] == pages[1] || pages[1] != pages[2] || !data.is_empty() {
        return Err("Incorrect page after navigation".into());
    }
    Ok(())
}

fn tile() -> Value {
    json!({"page_width":3000,"page_height":2000,"x":0,"y":1000})
}

/// A red square at the upper left and a separate last line of text.
pub fn one_page_pdf() -> Result<Vec<u8>> {
    let content = "1 0 0 rg 0 72 8 8 re f 0 g BT /F 12 Tf 12 32 Td [(Scrinium) -320 (PDF)] TJ 0 -16 Td (viewer) Tj ET";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 80] /Contents 4 0 R /Resources << /Font << /F 5 0 R >> >> >>",
        &format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ];
    let mut pdf = String::from("%PDF-1.7\n");
    let mut entries = String::from("0000000000 65535 f \n");
    for (index, obj) in objects.iter().enumerate() {
        writeln!(entries, "{:010} 00000 n ", pdf.len())?;
        writeln!(pdf, "{} 0 obj\n{obj}\nendobj", index + 1)?;
    }
    let position = pdf.len();
    let count = objects.len() + 1;
    writeln!(
        pdf,
        "xref\n0 {count}\n{entries}trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{position}\n%%EOF"
    )?;
    Ok(pdf.into_bytes())
}

fn request() -> Result<Vec<u8>> {
    let pdf = one_page_pdf()?;
    let mut data = vec![];
    frame(&mut data, &json!(pdf.len()))?;
    data.extend(pdf);
    for event in [
        json!({"Page":{"index":0,"width":120}}),
        json!({"Extract":{"index":0}}),
        json!({"Tile":{"index":0,"tile":tile()}}),
        json!({"Find":{"term":"scrinium PDF viewer","start":0}}),
    ] {
        frame(&mut data, &event)?
    }
    Ok(data)
}

pub(super) fn pdf_response(mut data: &[u8]) -> Result {
    if reply(&mut data)? != json!({"Ready":1}) {
        return Err("Expected one PDF page".into());
    }
    let page = reply(&mut data)?;
    let image = &page["Image"];
    let expected = "Scrinium PDF\nviewer";
    if image["width"] != 120 || image["height"] != 80 || image["text"] != expected {
        return Err("Unexpected PDF page size or displayed text".into());
    }
    let mut text = String::new();
    for item in image["glyphs"].as_array().ok_or("Missing glyphs")? {
        let [glyph, _] = item.as_array().ok_or("Expected glyph pair")?.as_slice() else {
            return Err("Invalid glyph".into());
        };
        text.push_str(glyph.as_str().ok_or("Invalid glyph text")?);
    }
    if text != expected {
        return Err("Mismatched glyphs".into());
    }
    let pixels = bytes(&mut data, 120 * 80 * 4)?;
    if !pixels.starts_with(&[0, 0, 255, 255]) || !pixels.ends_with(&[255; 4]) {
        return Err("Incorrect PDF raster colors".into());
    }
    if reply(&mut data)? != json!({"Text":{"index":0,"text":expected}})
        || reply(&mut data)? != json!({"Tile":tile()})
    {
        return Err("Wrong text index or zoom tile".into());
    }
    let tile = bytes(&mut data, 4_000_000)?;
    if !tile.starts_with(&[255; 4]) || !tile.as_chunks::<4>().0.contains(&[0, 0, 0, 255]) {
        return Err("Expected black text and clipped white margin".into());
    }
    if reply(&mut data)? != json!({"Found":0}) {
        return Err("Incorrect PDF search result".into());
    }
    // A closed stdin can elicit one final Stopped frame after the last reply.
    if !data.is_empty() && (reply(&mut data)? != json!({"Failed":"Stopped"}) || !data.is_empty()) {
        return Err("Incorrect PDF search result or trailing bytes".into());
    }
    Ok(())
}

pub(super) fn check(profile: &Profile, gui: &Path) -> Result {
    pdf_response(&worker(
        profile,
        gui,
        &["--pdf-render-worker"],
        &request()?,
        20,
        true,
    )?)?;
    let run = |mode: &str, data: &[u8], success: bool| {
        worker(
            profile,
            gui,
            &["--docx-page-worker", mode],
            data,
            45,
            success,
        )
    };
    let first = draft("Alpha", "")?;
    single(&run("0", &first, true)?)?;
    if !run("pdf", &first, true)?.starts_with(b"%PDF-") {
        return Err("Missing Word PDF".into());
    }
    let second = draft(
        "Alpha",
        "<w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>Last page</w:t></w:r></w:p>",
    )?;
    let mut commands = u32::try_from(second.len())?.to_le_bytes().to_vec();
    commands.extend(second);
    for i in [0_u32, 1, 1000] {
        commands.extend(i.to_le_bytes())
    }
    stream(&run("stream", &commands, true)?)?;
    if !run("stream", &u32::MAX.to_le_bytes(), false)?.is_empty()
        || !run("0", b"invalid input", false)?.is_empty()
    {
        return Err("Malformed or oversized DOCX returned output".into());
    }
    Ok(())
}
