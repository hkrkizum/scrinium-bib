//! Serialize safe output from the same runs that back the preview.
mod rtf;

use crate::{Error, Result, RichText, Run};
use std::{io::Write, path::Path};
use url::Url;

const HTML_START: &str =
    "<!doctype html><html><head><meta charset=\"utf-8\"><title>Scrinium Bib</title>";
const HTML_END: &str = "</body></html>";

// The CSP allows only the exact inline script below, even on a local file URL.
const PRINT_HEAD: &str = r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; base-uri 'none'; form-action 'none'; style-src 'unsafe-inline'; script-src 'sha256-MguIPR6qNR8D3B+eAlK+bIRTZe8t3wkOY4B/56Me9FU='">
<meta name="referrer" content="no-referrer">
<style>
body{line-height:1.45;overflow-wrap:anywhere}
@media screen{body{max-width:46em;margin:2em auto;padding:0 1em}aside{font:1rem sans-serif;margin-bottom:2rem}}
@media print{aside{display:none}p{break-inside:avoid}a{color:inherit}}
</style></head><body><aside>Print: Ctrl+P</aside>"#;
const PRINT_SCRIPT: &str = "<script>window.print()</script>";

/// The two clipboard representations of one immutable result.
#[derive(Clone, Debug)]
pub struct Document {
    /// Text grouped into one line per entry.
    pub plain: String,
    /// HTML fragment suitable for a clipboard supporting formatted text.
    pub html: String,
    /// Whether plain text drops semantic styling.
    pub lossy: bool,
}

impl Document {
    /// Format the completed selection. Empty rows cannot be silently skipped.
    pub fn new(rows: &[RichText], hanging_indent: bool) -> Result<Self> {
        validate(rows)?;
        let mut doc = Self {
            plain: String::new(),
            html: String::new(),
            lossy: false,
        };
        for row in rows {
            if !doc.plain.is_empty() {
                doc.plain.push('\n');
            }
            doc.html.push_str(if hanging_indent {
                "<p style=\"margin:0 0 0 2em;text-indent:-2em\">"
            } else {
                "<p style=\"margin:0\">"
            });
            for span in row {
                doc.plain.push_str(&span.text);
                doc.lossy |= span.superscript || span.subscript || span.bold || span.italic;
                fragment(&mut doc.html, span);
            }
            doc.html.push_str("</p>");
        }
        Ok(doc)
    }

    /// Write a complete UTF-8 file without overwriting a pre-existing destination.
    pub fn save(&self, path: &Path, html: bool) -> Result<()> {
        if html {
            save_parts(path, &[HTML_START, "</head><body>", &self.html, HTML_END])
        } else {
            save_parts(path, &[&self.plain])
        }
    }

    /// Write a printable HTML page to a new path. Generate its body only from
    /// escaped runs, never from a caller-supplied fragment or an external asset.
    pub fn save_printable(path: &Path, rows: &[RichText], hanging_indent: bool) -> Result<()> {
        let page = Self::new(rows, hanging_indent)?;
        save_parts(
            path,
            &[HTML_START, PRINT_HEAD, &page.html, PRINT_SCRIPT, HTML_END],
        )
    }
}

fn validate(rows: &[RichText]) -> Result<()> {
    if rows.is_empty() {
        return Err(Error::Invalid("No output".into()));
    }
    for row in rows {
        if !row.iter().any(|span| !span.text.trim().is_empty())
            || row.iter().any(|span| span.text.contains('\0'))
        {
            return Err(Error::Invalid("Incomplete output".into()));
        }
    }
    Ok(())
}

fn save_parts(path: &Path, parts: &[&str]) -> Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| Error::Invalid("Missing output folder".into()))?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    for part in parts {
        file.write_all(part.as_bytes())?;
    }
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}

fn escape(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\n' => out.push_str("<br>"),
            _ => out.push(ch),
        }
    }
}

fn safe_link(span: &Run) -> Option<Url> {
    let raw = span.url.as_deref()?;
    // Do not normalize controls or field delimiters into an active hyperlink.
    if raw.contains(['\\', '"', '{', '}']) || raw.contains(char::is_control) {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

fn fragment(out: &mut String, span: &Run) {
    let link = safe_link(span);
    if let Some(url) = &link {
        out.push_str("<a href=\"");
        escape(out, url.as_str());
        out.push_str("\">");
    }
    let tags = [
        (span.italic, "<em>", "</em>"),
        (span.bold, "<strong>", "</strong>"),
        (span.superscript, "<sup>", "</sup>"),
        (span.subscript, "<sub>", "</sub>"),
    ];
    for (on, open, _) in tags {
        if on {
            out.push_str(open);
        }
    }
    escape(out, &span.text);
    for (on, _, end) in tags.into_iter().rev() {
        if on {
            out.push_str(end);
        }
    }
    if link.is_some() {
        out.push_str("</a>");
    }
}
