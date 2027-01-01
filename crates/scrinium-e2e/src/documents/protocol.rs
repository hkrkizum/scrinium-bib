//! Binary worker framing and independent checks for PDF and ODT page output.
use super::inputs::{HEADER, ODF, TITLES, odt};
use crate::{
    documents::MIB,
    environment::{Owned, Profile, Result},
};
use serde_json::{Value, json};
use std::io::{Read, Seek, Write};
use std::{path::Path, time::Duration};
/// Append one length-prefixed JSON message to a worker request.
pub fn frame(output: &mut Vec<u8>, data: &Value) -> Result {
    let data = serde_json::to_vec(data)?;
    output.extend_from_slice(&u32::try_from(data.len())?.to_le_bytes());
    output.extend(data);
    Ok(())
}

/// Decode a length-prefixed JSON message and advance past it, preserving any raster.
pub fn reply(stream: &mut &[u8]) -> Result<Value> {
    let mut len = [0; 4];
    stream.read_exact(&mut len)?;
    let (json, rest) = stream
        .split_at_checked(u32::from_le_bytes(len) as usize)
        .ok_or("Truncated worker frame")?;
    *stream = rest;
    Ok(serde_json::from_slice(json)?)
}

pub(super) fn pdf_text(mut stream: &[u8]) -> Result {
    if reply(&mut stream)? != json!({"Ready":1}) {
        return Err("Unexpected PDF page count".into());
    }
    let image = reply(&mut stream)?;
    let text = image["Image"]["text"].as_str().ok_or("Missing PDF text")?;
    if !text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .contains(&format!("{HEADER} First (1) end Second (2) Repeat (1)"))
        || TITLES.iter().any(|title| text.matches(title).count() != 1)
    {
        return Err(format!("Unexpected PDF text: {text}").into());
    }
    Ok(())
}

pub(super) fn verify_pdf(profile: &Profile, binary: &Path, bytes: &[u8]) -> Result {
    if !bytes.starts_with(b"%PDF-") || !bytes.trim_ascii_end().ends_with(b"%%EOF") {
        return Err("Missing or truncated PDF".into());
    }
    let mut request = vec![];
    frame(&mut request, &json!(bytes.len()))?;
    request.extend_from_slice(bytes);
    frame(&mut request, &json!({"Page":{"index":0,"width":800}}))?;
    pdf_text(&worker(
        profile,
        binary,
        &["--pdf-render-worker"],
        &request,
        20,
        true,
    )?)
}

pub(crate) fn worker(
    profile: &Profile,
    binary: &Path,
    args: &[&str],
    input: &[u8],
    seconds: u64,
    success: bool,
) -> Result<Vec<u8>> {
    let mut source = tempfile::tempfile_in(profile.root())?;
    source.write_all(input)?;
    source.rewind()?;
    let mut output = tempfile::tempfile_in(profile.root())?;
    let mut command = profile.command(binary);
    #[cfg(windows)]
    {
        command
            .env("TEMP", profile.root())
            .env("TMP", profile.root())
            .env("USERPROFILE", profile.root());
        for key in [
            "SystemRoot",
            "WINDIR",
            "GITHUB_ACTIONS",
            "RUNNER_ENVIRONMENT",
            "SCRINIUM_TEST_STYLE_CLIPBOARD",
        ] {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
    }
    let status = Owned::spawn(command.args(args).stdin(source).stdout(output.try_clone()?))?
        .wait(Duration::from_secs(seconds))?;
    if status.code().is_none() || status.success() != success {
        return Err(format!("{args:?}: unexpected worker exit {status}").into());
    }
    output.rewind()?;
    let mut frames = vec![];
    // Three streamed BGRA rasters and a 32 MiB map must fit together.
    let limit = if args == ["--docx-page-worker", "stream"] {
        144 * MIB
    } else {
        32 * MIB
    };
    output.take(limit + 1).read_to_end(&mut frames)?;
    if frames.len() as u64 > limit {
        return Err("Oversized worker output".into());
    }
    Ok(frames)
}

pub(super) fn odt_page(mut stream: &[u8]) -> Result {
    fn count(input: &mut &[u8]) -> Result<usize> {
        let mut bytes = [0; 4];
        input.read_exact(&mut bytes)?;
        Ok(u32::from_le_bytes(bytes) as usize)
    }
    let length = count(&mut stream)?;
    let (atlas, mut image) = stream.split_at_checked(length).ok_or("Missing ODT text")?;
    for s in ["First [[cite:Alpha]] end", "A   \t[[cite:Beta]]"] {
        if !atlas.windows(s.len()).any(|w| w == s.as_bytes()) {
            return Err(format!("Missing ODT text: {s}").into());
        }
    }
    let pages = count(&mut image)?;
    let width = count(&mut image)?;
    let height = count(&mut image)?;
    let _points = count(&mut image)?;
    let size = width.checked_mul(height).and_then(|n| n.checked_mul(4));
    if pages != 1 || Some(image.len()) != size || !image.iter().any(|b| *b < 160) {
        return Err("Invalid or blank ODT page".into());
    }
    Ok(())
}

/// Exercise the packaged ODT worker without any Writer installation.
pub fn check_odt_worker(binary: &Path) -> Result {
    let profile = Profile::new()?;
    let data = odt(
        "Alpha",
        r#"<text:p>A<text:s text:c="3"/><text:tab/>[[cite:Beta]]</text:p>"#,
        None,
    )?;
    let mut request = u32::try_from(data.len())?.to_le_bytes().to_vec();
    request.extend_from_slice(&data);
    request.extend_from_slice(&0_u32.to_le_bytes());
    let render = |mode: &str, input: &[u8], success| {
        worker(
            &profile,
            binary,
            &["--docx-page-worker", mode],
            input,
            45,
            success,
        )
    };
    odt_page(&render("stream", &request, true)?)?;
    if !render("pdf", &data, true)?.starts_with(b"%PDF-") {
        return Err("Missing ODT PDF".into());
    }
    let oversized = format!(
        r#"<office:document-styles xmlns:office="{ODF}office:1.0"
 xmlns:text="{ODF}text:1.0" xmlns:style="{ODF}style:1.0" xmlns:fo="{ODF}xsl-fo-compatible:1.0" office:version="1.3">
 <office:automatic-styles><style:page-layout style:name="pm">
 <style:page-layout-properties fo:page-width="6in" fo:page-height="4in" fo:margin-top="0.5in" fo:margin-bottom="0.5in"/>
 <style:header-style><style:header-footer-properties fo:min-height="5in"/></style:header-style>
 </style:page-layout></office:automatic-styles>
 <office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm">
 <style:header><text:p>Header</text:p></style:header>
 </style:master-page></office:master-styles></office:document-styles>"#
    );
    if !render("pdf", &odt("Alpha", "", Some(&oversized))?, false)?.is_empty() {
        return Err("ODT with no room for its body produced output".into());
    }
    Ok(())
}
